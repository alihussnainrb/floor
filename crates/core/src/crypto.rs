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
