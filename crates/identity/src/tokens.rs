//! Opaque bearer tokens. The plaintext goes to the client once; Postgres stores only a SHA-256.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// Console session tokens.
pub const SESSION_PREFIX: &str = "fls_";
/// One-time invite / password-reset link tokens.
pub const LINK_PREFIX: &str = "flk_";
/// SSO sessions held in the hosted sign-in cookie.
pub const SSO_PREFIX: &str = "fss_";
/// One-time OIDC authorization codes.
pub const CODE_PREFIX: &str = "flc_";
/// Rotating OIDC refresh tokens.
pub const REFRESH_PREFIX: &str = "flr_";

pub fn generate(prefix: &str) -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes)))
}

pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_prefixed_unique_and_url_safe() {
        let a = generate(SESSION_PREFIX).unwrap();
        let b = generate(SESSION_PREFIX).unwrap();
        assert!(a.starts_with("fls_"));
        assert_ne!(a, b);
        assert!(
            a[4..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(hash(&a).len(), 32);
    }
}
