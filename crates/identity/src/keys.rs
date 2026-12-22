//! ES256 signing keys and compact JWTs (RFC 7515/7519) for ID and access tokens.
//!
//! Private keys are sealed with the floord master key. The JWKS (`/.well-known/jwks.json`)
//! lists active keys plus keys retired in the last week, so tokens stay verifiable across a
//! rotation.

use anyhow::{Context, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_core::crypto::Sealed;
use floor_core::{Result, SecretBox};
use p256::ecdsa::signature::{Signer, Verifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

pub struct ActiveKey {
    pub kid: String,
    key: SigningKey,
}

fn seal_name(kid: &str) -> String {
    format!("signing-key:{kid}")
}

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn generate() -> anyhow::Result<SigningKey> {
    // A random 32-byte string is a valid P-256 scalar with overwhelming probability.
    for _ in 0..8 {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| anyhow!("os rng: {e}"))?;
        if let Ok(key) = SigningKey::from_slice(&bytes) {
            return Ok(key);
        }
    }
    bail!("could not generate a signing key")
}

/// Uncompressed SEC1 point split into JWK coordinates.
fn coordinates(vk: &VerifyingKey) -> ([u8; 32], [u8; 32]) {
    let point = vk.to_sec1_point(false);
    let bytes = point.as_bytes();
    let mut x = [0u8; 32];
    let mut y = [0u8; 32];
    x.copy_from_slice(&bytes[1..33]);
    y.copy_from_slice(&bytes[33..65]);
    (x, y)
}

fn public_jwk(vk: &VerifyingKey, kid: &str) -> Value {
    let (x, y) = coordinates(vk);
    json!({ "kty": "EC", "crv": "P-256", "x": b64(&x), "y": b64(&y), "use": "sig", "alg": "ES256", "kid": kid })
}

pub fn verifying_key_from_jwk(jwk: &Value) -> anyhow::Result<VerifyingKey> {
    let coord = |name: &str| -> anyhow::Result<Vec<u8>> {
        let s = jwk[name]
            .as_str()
            .with_context(|| format!("jwk has no {name}"))?;
        Ok(URL_SAFE_NO_PAD.decode(s)?)
    };
    let mut sec1 = vec![0x04];
    sec1.extend(coord("x")?);
    sec1.extend(coord("y")?);
    VerifyingKey::from_sec1_bytes(&sec1).map_err(|_| anyhow!("invalid public key"))
}

/// Uncompressed SEC1 encoding (65 bytes) of a public key, for storage.
pub fn sec1_bytes(vk: &VerifyingKey) -> Vec<u8> {
    vk.to_sec1_point(false).as_bytes().to_vec()
}

pub fn verifying_key_from_sec1(bytes: &[u8]) -> anyhow::Result<VerifyingKey> {
    VerifyingKey::from_sec1_bytes(bytes).map_err(|_| anyhow!("invalid public key"))
}

/// Check an ES256 JWT's signature against a given key (e.g. a device's) and return its claims.
/// Callers check `iss`, `aud` and timing themselves.
pub fn verify_es256(token: &str, vk: &VerifyingKey) -> std::result::Result<Value, InvalidToken> {
    let mut parts = token.split('.');
    let (Some(h), Some(p), Some(s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(InvalidToken("malformed"));
    };
    let decode = |s: &str| {
        URL_SAFE_NO_PAD
            .decode(s)
            .map_err(|_| InvalidToken("bad base64"))
    };
    let header: Value =
        serde_json::from_slice(&decode(h)?).map_err(|_| InvalidToken("bad header"))?;
    if header["alg"] != "ES256" {
        return Err(InvalidToken("unexpected alg"));
    }
    let sig = Signature::from_slice(&decode(s)?).map_err(|_| InvalidToken("bad signature"))?;
    vk.verify(format!("{h}.{p}").as_bytes(), &sig)
        .map_err(|_| InvalidToken("signature mismatch"))?;
    serde_json::from_slice(&decode(p)?).map_err(|_| InvalidToken("bad payload"))
}

/// Make sure there is an active signing key, creating one on first start.
pub async fn ensure_active(db: &PgPool, secrets: &SecretBox) -> Result<()> {
    let exists: Option<String> = sqlx::query_scalar(
        "SELECT kid FROM identity.signing_keys WHERE retired_at IS NULL LIMIT 1",
    )
    .fetch_optional(db)
    .await?;
    if exists.is_some() {
        return Ok(());
    }
    let key = generate()?;
    let (x, y) = coordinates(key.verifying_key());
    let mut h = Sha256::new();
    h.update(x);
    h.update(y);
    let kid = b64(&h.finalize()[..12]);
    let sealed = secrets.seal(Uuid::nil(), &seal_name(&kid), &key.to_bytes())?;
    sqlx::query(
        "INSERT INTO identity.signing_keys (kid, sealed_key, seal_key_id, public_jwk)
         VALUES ($1, $2, $3, $4) ON CONFLICT (kid) DO NOTHING",
    )
    .bind(&kid)
    .bind(&sealed.bytes)
    .bind(sealed.key_id)
    .bind(public_jwk(key.verifying_key(), &kid))
    .execute(db)
    .await?;
    tracing::info!(%kid, "created token signing key");
    Ok(())
}

pub async fn active(db: &PgPool, secrets: &SecretBox) -> Result<ActiveKey> {
    const SQL: &str = "SELECT kid, sealed_key, seal_key_id FROM identity.signing_keys
                       WHERE retired_at IS NULL ORDER BY created_at DESC LIMIT 1";
    let mut row: Option<(String, Vec<u8>, i16)> = sqlx::query_as(SQL).fetch_optional(db).await?;
    if row.is_none() {
        // floord creates one at startup; this covers a fresh database in tests or tooling.
        ensure_active(db, secrets).await?;
        row = sqlx::query_as(SQL).fetch_optional(db).await?;
    }
    let Some((kid, bytes, key_id)) = row else {
        return Err(anyhow!("no active signing key").into());
    };
    let raw = secrets.open(Uuid::nil(), &seal_name(&kid), &Sealed { key_id, bytes })?;
    let key = SigningKey::from_slice(&raw).map_err(|_| anyhow!("stored signing key is invalid"))?;
    Ok(ActiveKey { kid, key })
}

pub async fn jwks(db: &PgPool) -> Result<Value> {
    let keys: Vec<Value> = sqlx::query_scalar(
        "SELECT public_jwk FROM identity.signing_keys
         WHERE retired_at IS NULL OR retired_at > now() - interval '7 days'
         ORDER BY created_at DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(json!({ "keys": keys }))
}

pub fn sign(key: &ActiveKey, claims: &Value) -> Result<String> {
    let header = json!({ "alg": "ES256", "typ": "JWT", "kid": key.kid });
    let input = format!(
        "{}.{}",
        b64(&serde_json::to_vec(&header).map_err(anyhow::Error::from)?),
        b64(&serde_json::to_vec(claims).map_err(anyhow::Error::from)?)
    );
    let sig: Signature = key.key.sign(input.as_bytes());
    Ok(format!("{input}.{}", b64(&sig.to_bytes())))
}

/// Why a token was rejected; callers turn this into a 401 without detail.
#[derive(Debug)]
pub struct InvalidToken(pub &'static str);

const LOOKUP_FAILED: &str = "key lookup failed";

impl InvalidToken {
    /// The token couldn't be checked (the database is away): nothing says it's wrong.
    pub fn is_unavailable(&self) -> bool {
        self.0 == LOOKUP_FAILED
    }
}

/// Check signature, issuer and expiry; return the claims.
/// Verifying keys by kid, so checking a token (every device's MQTT sign-in, every API call
/// with a Floor token) needn't ask Postgres. Keys are never deleted, only retired from signing,
/// so a key found stays right; an unknown kid is asked again after a minute.
type KeyCache = std::collections::HashMap<String, (Option<VerifyingKey>, std::time::Instant)>;
static KEYS: std::sync::LazyLock<std::sync::Mutex<KeyCache>> =
    std::sync::LazyLock::new(Default::default);

async fn verifying_key(db: &PgPool, kid: &str) -> std::result::Result<VerifyingKey, InvalidToken> {
    const UNKNOWN_FOR: std::time::Duration = std::time::Duration::from_secs(60);
    if let Some((found, at)) = KEYS.lock().expect("keys cache").get(kid).cloned() {
        match found {
            Some(vk) => return Ok(vk),
            None if at.elapsed() < UNKNOWN_FOR => return Err(InvalidToken("unknown kid")),
            None => {}
        }
    }
    let jwk: Option<Value> =
        sqlx::query_scalar("SELECT public_jwk FROM identity.signing_keys WHERE kid = $1")
            .bind(kid)
            .fetch_optional(db)
            .await
            .map_err(|_| InvalidToken(LOOKUP_FAILED))?;
    let vk = match jwk {
        Some(j) => Some(verifying_key_from_jwk(&j).map_err(|_| InvalidToken("bad key"))?),
        None => None,
    };
    let mut cache = KEYS.lock().expect("keys cache");
    // Made-up kids can't grow it without bound.
    if cache.len() > 1000 {
        cache.retain(|_, (k, _)| k.is_some());
    }
    if cache.len() <= 1000 || vk.is_some() {
        cache.insert(kid.to_owned(), (vk, std::time::Instant::now()));
    }
    vk.ok_or(InvalidToken("unknown kid"))
}

pub async fn verify(
    db: &PgPool,
    token: &str,
    issuer: &str,
) -> std::result::Result<Value, InvalidToken> {
    let mut parts = token.split('.');
    let (Some(h), Some(p), Some(s), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(InvalidToken("malformed"));
    };
    let decode = |s: &str| {
        URL_SAFE_NO_PAD
            .decode(s)
            .map_err(|_| InvalidToken("bad base64"))
    };
    let header: Value =
        serde_json::from_slice(&decode(h)?).map_err(|_| InvalidToken("bad header"))?;
    if header["alg"] != "ES256" {
        return Err(InvalidToken("unexpected alg"));
    }
    let kid = header["kid"].as_str().ok_or(InvalidToken("no kid"))?;
    let vk = verifying_key(db, kid).await?;
    let sig = Signature::from_slice(&decode(s)?).map_err(|_| InvalidToken("bad signature"))?;
    vk.verify(format!("{h}.{p}").as_bytes(), &sig)
        .map_err(|_| InvalidToken("signature mismatch"))?;

    let claims: Value =
        serde_json::from_slice(&decode(p)?).map_err(|_| InvalidToken("bad payload"))?;
    if claims["iss"] != issuer {
        return Err(InvalidToken("wrong issuer"));
    }
    let exp = claims["exp"].as_i64().ok_or(InvalidToken("no exp"))?;
    if exp <= OffsetDateTime::now_utc().unix_timestamp() {
        return Err(InvalidToken("expired"));
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwk_round_trip_and_signature() {
        let key = generate().unwrap();
        let jwk = public_jwk(key.verifying_key(), "k1");
        let vk = verifying_key_from_jwk(&jwk).unwrap();
        let sig: Signature = key.sign(b"hello");
        assert!(vk.verify(b"hello", &sig).is_ok());
        assert!(vk.verify(b"hellp", &sig).is_err());
        assert_eq!(sig.to_bytes().len(), 64);
    }
}
