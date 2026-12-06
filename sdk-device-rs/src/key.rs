use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use serde_json::{Value, json};

use crate::{Error, Result};

/// The device's P-256 key. Floor keeps only the public half.
///
/// Make it on first boot, keep it, and make a new one only on factory reset: a new key for an
/// active hardware ID is refused until an operator revokes the old one.
#[derive(Clone)]
pub struct DeviceKey {
    key: SigningKey,
}

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceKey")
            .field("public", &self.public_jwk())
            .finish_non_exhaustive()
    }
}

impl DeviceKey {
    /// A new random key.
    pub fn generate() -> Result<Self> {
        loop {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|e| Error::Key(format!("os rng: {e}")))?;
            // A random 32 bytes is almost always a valid scalar; draw again if not.
            if let Ok(key) = SigningKey::from_slice(&bytes) {
                return Ok(Self { key });
            }
        }
    }

    /// The key from its 32-byte private scalar.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        SigningKey::from_slice(bytes)
            .map(|key| Self { key })
            .map_err(|_| Error::Key("not a P-256 private key".into()))
    }

    /// The 32-byte private scalar, to keep (in a secure element, a TPM or a root-only file).
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out.copy_from_slice(&self.key.to_bytes());
        out
    }

    /// Read the key from `path` (64 hex characters, as `floor devices simulate` keeps it), or
    /// make one and write it there, readable only by its owner. Returns the key and whether it
    /// was made now.
    pub fn load_or_create(path: impl AsRef<Path>) -> Result<(Self, bool)> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(text) => Ok((Self::from_bytes(&from_hex(text.trim())?)?, false)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let key = Self::generate()?;
                write_private(path, to_hex(&key.to_bytes()).as_bytes())?;
                Ok((key, true))
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn verifying_key(&self) -> VerifyingKey {
        *self.key.verifying_key()
    }

    /// The public key as a JWK, as the claim sends it.
    pub fn public_jwk(&self) -> Value {
        let point = self.key.verifying_key().to_sec1_point(false);
        let p = point.as_bytes();
        json!({
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&p[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&p[33..65]),
        })
    }

    /// The short ES256 JWT that proves the device holds its key: `iss` is
    /// `<project>/<hardware id>`, `aud` Floor's token URL, and it lives two minutes.
    pub fn assertion(&self, iss: &str, aud: &str, now: i64) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"ES256","typ":"JWT"}"#);
        let claims = json!({ "iss": iss, "aud": aud, "iat": now, "exp": now + 120 });
        let input = format!("{header}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let sig: Signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return Err(Error::Key("the key file isn't hex".into()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| Error::Key("the key file isn't hex".into()))
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(data)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;

    #[test]
    fn assertion_verifies_with_the_public_key() {
        let key = DeviceKey::generate().unwrap();
        let jwt = key.assertion("sl/SL-GW-0142", "https://floor.test/v1/devices/token", 1000);
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0], "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9");
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], "sl/SL-GW-0142");
        assert_eq!(claims["aud"], "https://floor.test/v1/devices/token");
        assert_eq!(
            claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
            120
        );

        // Checked the way Floor does: the key rebuilt from the JWK the claim sent.
        let jwk = key.public_jwk();
        let mut sec1 = vec![4u8];
        sec1.extend(URL_SAFE_NO_PAD.decode(jwk["x"].as_str().unwrap()).unwrap());
        sec1.extend(URL_SAFE_NO_PAD.decode(jwk["y"].as_str().unwrap()).unwrap());
        let vk = VerifyingKey::from_sec1_bytes(&sec1).unwrap();
        let sig = Signature::from_slice(&URL_SAFE_NO_PAD.decode(parts[2]).unwrap()).unwrap();
        vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();
    }

    #[test]
    fn key_files() {
        let dir = std::env::temp_dir().join(format!("floor-device-key-{}", std::process::id()));
        let path = dir.join("dev.key");
        let _ = std::fs::remove_file(&path);
        let (a, made) = DeviceKey::load_or_create(&path).unwrap();
        assert!(made);
        let (b, made) = DeviceKey::load_or_create(&path).unwrap();
        assert!(!made);
        assert_eq!(a.to_bytes(), b.to_bytes());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&path, "zz").unwrap();
        assert!(DeviceKey::load_or_create(&path).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(DeviceKey::from_bytes(&[0u8; 32]).is_err());
    }
}
