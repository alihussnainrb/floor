//! Envelope for secrets at rest: XChaCha20-Poly1305 under the server master key.
//!
//! Each ciphertext is bound to its row (`project_id` + secret name) through the AEAD
//! associated data, so a value copied into another project or name fails to decrypt.
//! `key_id` is stored alongside so the master key can be rotated later.

use anyhow::{Context, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use uuid::Uuid;

const NONCE_LEN: usize = 24;
const CURRENT_KEY_ID: i16 = 1;

#[derive(Clone)]
pub struct SecretBox {
    cipher: XChaCha20Poly1305,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox(..)")
    }
}

/// A sealed value as stored in Postgres: `nonce || ciphertext`.
#[derive(Debug, Clone)]
pub struct Sealed {
    pub key_id: i16,
    pub bytes: Vec<u8>,
}

impl SecretBox {
    /// `master_key` is 32 random bytes, base64-encoded (`openssl rand -base64 32`).
    pub fn from_base64(master_key: &str) -> anyhow::Result<Self> {
        let key = STANDARD
            .decode(master_key.trim())
            .context("master key is not valid base64")?;
        if key.len() != 32 {
            bail!("master key must be 32 bytes, got {}", key.len());
        }
        let cipher = XChaCha20Poly1305::new_from_slice(&key).map_err(|_| anyhow!("bad key"))?;
        Ok(Self { cipher })
    }

    pub fn seal(&self, project_id: Uuid, name: &str, plaintext: &[u8]) -> anyhow::Result<Sealed> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom_fill(&mut nonce)?;
        let aad = associated_data(project_id, name);
        let ciphertext = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow!("encryption failed"))?;
        let mut bytes = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        bytes.extend_from_slice(&nonce);
        bytes.extend_from_slice(&ciphertext);
        Ok(Sealed {
            key_id: CURRENT_KEY_ID,
            bytes,
        })
    }

    pub fn open(&self, project_id: Uuid, name: &str, sealed: &Sealed) -> anyhow::Result<Vec<u8>> {
        if sealed.key_id != CURRENT_KEY_ID {
            bail!("unknown key id {}", sealed.key_id);
        }
        if sealed.bytes.len() <= NONCE_LEN {
            bail!("sealed value too short");
        }
        let (nonce, ciphertext) = sealed.bytes.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| anyhow!("bad nonce"))?;
        let aad = associated_data(project_id, name);
        self.cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| anyhow!("decryption failed"))
    }
}

/// How much of a file one sealed piece holds.
pub const FILE_PIECE: usize = 1024 * 1024;
const TAG_LEN: usize = 16;
const FILE_MAGIC: &[u8; 8] = b"FLOORBK1";
const FILE_PREFIX_LEN: usize = 19;
/// What a sealed file starts with: what it is, and its nonces' random part.
pub const FILE_HEADER_LEN: usize = FILE_MAGIC.len() + FILE_PREFIX_LEN;

/// How many bytes a file of `plain` bytes takes once sealed: it can be told without reading it.
pub fn sealed_file_len(plain: u64) -> u64 {
    let pieces = plain.div_ceil(FILE_PIECE as u64).max(1);
    FILE_HEADER_LEN as u64 + plain + pieces * TAG_LEN as u64
}

/// A file sealed or opened piece by piece, so one of any size needs little memory. Each piece has
/// its number and whether it is the last in its nonce (the STREAM construction): pieces that are
/// swapped, left out or cut off don't open. The file's name is bound to it as well.
pub struct FileCipher {
    cipher: XChaCha20Poly1305,
    prefix: [u8; FILE_PREFIX_LEN],
    aad: Vec<u8>,
    piece: u32,
}

impl SecretBox {
    /// Seal a file: write the header first, then every piece, each [`FILE_PIECE`] bytes but the
    /// last. An empty file is one empty piece.
    pub fn seal_file(&self, name: &str) -> anyhow::Result<([u8; FILE_HEADER_LEN], FileCipher)> {
        let mut prefix = [0u8; FILE_PREFIX_LEN];
        getrandom_fill(&mut prefix)?;
        let mut header = [0u8; FILE_HEADER_LEN];
        header[..FILE_MAGIC.len()].copy_from_slice(FILE_MAGIC);
        header[FILE_MAGIC.len()..].copy_from_slice(&prefix);
        Ok((header, self.file(name, prefix)))
    }

    /// Open a sealed file, given its header. Its pieces are [`FILE_PIECE`] and 16 bytes long.
    pub fn open_file(&self, name: &str, header: &[u8]) -> anyhow::Result<FileCipher> {
        let prefix = header
            .strip_prefix(FILE_MAGIC)
            .and_then(|p| p.try_into().ok())
            .context("not a file Floor sealed")?;
        Ok(self.file(name, prefix))
    }

    fn file(&self, name: &str, prefix: [u8; FILE_PREFIX_LEN]) -> FileCipher {
        FileCipher {
            cipher: self.cipher.clone(),
            prefix,
            aad: format!("floor:file:{name}").into_bytes(),
            piece: 0,
        }
    }
}

impl FileCipher {
    fn next_nonce(&mut self, last: bool) -> anyhow::Result<XNonce> {
        let mut nonce = [0u8; NONCE_LEN];
        nonce[..FILE_PREFIX_LEN].copy_from_slice(&self.prefix);
        nonce[FILE_PREFIX_LEN..NONCE_LEN - 1].copy_from_slice(&self.piece.to_be_bytes());
        nonce[NONCE_LEN - 1] = u8::from(last);
        self.piece = self.piece.checked_add(1).context("the file is too big")?;
        Ok(XNonce::from(nonce))
    }

    pub fn seal(&mut self, piece: &[u8], last: bool) -> anyhow::Result<Vec<u8>> {
        let nonce = self.next_nonce(last)?;
        self.cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: piece,
                    aad: &self.aad,
                },
            )
            .map_err(|_| anyhow!("encryption failed"))
    }

    pub fn open(&mut self, piece: &[u8], last: bool) -> anyhow::Result<Vec<u8>> {
        let nonce = self.next_nonce(last)?;
        self.cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: piece,
                    aad: &self.aad,
                },
            )
            .map_err(|_| anyhow!("it doesn't open: another master key, or not the file it was"))
    }
}

fn associated_data(project_id: Uuid, name: &str) -> Vec<u8> {
    format!("floor:secret:{project_id}:{name}").into_bytes()
}

fn getrandom_fill(buf: &mut [u8]) -> anyhow::Result<()> {
    getrandom::fill(buf).map_err(|e| anyhow!("os rng: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_box() -> SecretBox {
        SecretBox::from_base64(&STANDARD.encode([7u8; 32])).unwrap()
    }

    #[test]
    fn round_trip() {
        let sb = test_box();
        let id = Uuid::now_v7();
        let sealed = sb.seal(id, "SMTP_PASSWORD", b"hunter2").unwrap();
        assert_eq!(sb.open(id, "SMTP_PASSWORD", &sealed).unwrap(), b"hunter2");
    }

    #[test]
    fn files_in_pieces() {
        let sb = test_box();
        let sealed = |pieces: &[&[u8]]| {
            let (header, mut c) = sb.seal_file("p/a.jpg").unwrap();
            let n = pieces.len();
            let out: Vec<Vec<u8>> = pieces
                .iter()
                .enumerate()
                .map(|(i, p)| c.seal(p, i + 1 == n).unwrap())
                .collect();
            (header, out)
        };
        let full = vec![1u8; FILE_PIECE];
        let (h, p) = sealed(&[&full, b"end"]);
        let bytes = h.len() + p.iter().map(Vec::len).sum::<usize>();
        assert_eq!(bytes as u64, sealed_file_len(FILE_PIECE as u64 + 3));
        let mut o = sb.open_file("p/a.jpg", &h).unwrap();
        assert_eq!(o.open(&p[0], false).unwrap(), full);
        assert_eq!(o.open(&p[1], true).unwrap(), b"end");
        // Cut off, out of order, or under another name.
        assert!(
            sb.open_file("p/a.jpg", &h)
                .unwrap()
                .open(&p[0], true)
                .is_err()
        );
        assert!(
            sb.open_file("p/a.jpg", &h)
                .unwrap()
                .open(&p[1], true)
                .is_err()
        );
        assert!(
            sb.open_file("p/b.jpg", &h)
                .unwrap()
                .open(&p[0], false)
                .is_err()
        );
        assert!(sb.open_file("p/a.jpg", b"something else").is_err());

        let (h, p) = sealed(&[b""]);
        assert_eq!((h.len() + p[0].len()) as u64, sealed_file_len(0));
        assert_eq!(
            sb.open_file("p/a.jpg", &h)
                .unwrap()
                .open(&p[0], true)
                .unwrap(),
            b""
        );
        assert_eq!(
            sealed_file_len(FILE_PIECE as u64),
            27 + FILE_PIECE as u64 + 16
        );
    }

    #[test]
    fn nonces_differ() {
        let sb = test_box();
        let id = Uuid::now_v7();
        let a = sb.seal(id, "A", b"same").unwrap();
        let b = sb.seal(id, "A", b"same").unwrap();
        assert_ne!(a.bytes, b.bytes);
    }

    #[test]
    fn bound_to_row() {
        let sb = test_box();
        let id = Uuid::now_v7();
        let sealed = sb.seal(id, "A", b"v").unwrap();
        assert!(sb.open(id, "B", &sealed).is_err());
        assert!(sb.open(Uuid::now_v7(), "A", &sealed).is_err());
    }

    #[test]
    fn tamper_detected() {
        let sb = test_box();
        let id = Uuid::now_v7();
        let mut sealed = sb.seal(id, "A", b"v").unwrap();
        let last = sealed.bytes.len() - 1;
        sealed.bytes[last] ^= 1;
        assert!(sb.open(id, "A", &sealed).is_err());
    }

    #[test]
    fn rejects_short_key() {
        assert!(SecretBox::from_base64(&STANDARD.encode([1u8; 16])).is_err());
    }
}
