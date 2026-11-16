//! Signing keys: the P-256 public keys a project's CI signs releases with. Floor only ever holds
//! the public half.

use floor::api::{AddSigningKey, SigningKey};
use floor_core::{Error, Result, projects};
use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{DerSignature, Signature, VerifyingKey};
use p256::pkcs8::{DecodePublicKey, EncodePublicKey};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

/// Parse a PEM public key; returns it normalised and its fingerprint.
pub(crate) fn parse(pem: &str) -> Result<(VerifyingKey, String, String)> {
    let key = VerifyingKey::from_public_key_pem(pem.trim()).map_err(|_| {
        Error::invalid(
            "the public key must be a P-256 PEM (-----BEGIN PUBLIC KEY-----), e.g. from \
             openssl ec -in key.pem -pubout",
        )
    })?;
    let der = key
        .to_public_key_der()
        .map_err(|e| Error::Internal(anyhow::anyhow!("encoding the key: {e}")))?;
    let pem = key
        .to_public_key_pem(Default::default())
        .map_err(|e| Error::Internal(anyhow::anyhow!("encoding the key: {e}")))?;
    let fingerprint = hex::encode(Sha256::digest(der.as_bytes()));
    Ok((key, pem, fingerprint))
}

/// A signature in DER (what openssl writes) or raw r||s.
pub(crate) fn signature(bytes: &[u8]) -> Option<Signature> {
    if let Ok(der) = DerSignature::from_bytes(bytes) {
        return Signature::try_from(der).ok();
    }
    Signature::from_slice(bytes).ok()
}

/// Does `sig` sign `digest` (SHA-256 of the file) under `key`? ECDSA signatures with a high S
/// are accepted too, since openssl makes them.
pub(crate) fn verifies(key: &VerifyingKey, digest: &[u8], sig: &Signature) -> bool {
    key.verify_prehash(digest, sig).is_ok()
        || key.verify_prehash(digest, &sig.normalize_s()).is_ok()
}

#[derive(sqlx::FromRow)]
struct KeyRow {
    id: Uuid,
    project: String,
    name: String,
    public_key: String,
    fingerprint: String,
    created_at: OffsetDateTime,
    revoked_at: Option<OffsetDateTime>,
}

fn to_api(r: KeyRow) -> SigningKey {
    SigningKey {
        id: r.id,
        project: r.project,
        name: r.name,
        fingerprint: r.fingerprint,
        public_key: r.public_key,
        created_at: r.created_at,
        revoked_at: r.revoked_at,
    }
}

pub async fn list(db: &PgPool, slug: &str) -> Result<Vec<SigningKey>> {
    projects::id_for_slug(db, slug).await?;
    let rows: Vec<KeyRow> = sqlx::query_as(
        "SELECT k.id, p.slug AS project, k.name, k.public_key, k.fingerprint, k.created_at,
                k.revoked_at
           FROM releases.signing_keys k JOIN core.projects p ON p.id = k.project_id
          WHERE p.slug = $1 ORDER BY k.created_at",
    )
    .bind(slug)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(to_api).collect())
}

pub async fn add(db: &PgPool, slug: &str, input: AddSigningKey) -> Result<SigningKey> {
    let name = input.name.trim();
    let ok = !name.is_empty()
        && name.len() <= 63
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if !ok {
        return Err(Error::invalid(format!(
            "key name {name:?} must be lowercase letters, digits, dots, dashes and underscores"
        )));
    }
    let (_, pem, fingerprint) = parse(&input.public_key)?;
    let project_id = projects::id_for_slug(db, slug).await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO releases.signing_keys (id, project_id, name, public_key, fingerprint)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(project_id)
    .bind(name)
    .bind(&pem)
    .bind(&fingerprint)
    .execute(db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict(format!("{slug} already has a key named {name}"))
        }
        _ => e.into(),
    })?;
    Ok(list(db, slug)
        .await?
        .into_iter()
        .find(|k| k.id == id)
        .expect("just added"))
}

/// Releases signed by a revoked key stay as they are; new uploads need another key.
pub async fn revoke(db: &PgPool, slug: &str, name: &str) -> Result<()> {
    let done = sqlx::query(
        "UPDATE releases.signing_keys k SET revoked_at = now()
           FROM core.projects p
          WHERE p.id = k.project_id AND p.slug = $1 AND k.name = $2 AND k.revoked_at IS NULL",
    )
    .bind(slug)
    .bind(name)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!(
            "{slug} has no active key named {name}"
        )));
    }
    Ok(())
}

/// The project's active keys, to check a signature against.
pub(crate) async fn active(
    db: &PgPool,
    project_id: Uuid,
) -> Result<Vec<(Uuid, String, VerifyingKey)>> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id, name, public_key FROM releases.signing_keys
          WHERE project_id = $1 AND revoked_at IS NULL",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, name, pem)| parse(&pem).ok().map(|(k, _, _)| (id, name, k)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::SigningKey as Secret;
    use p256::ecdsa::signature::hazmat::PrehashSigner;

    #[test]
    fn sign_and_verify_der_and_raw() {
        let secret = Secret::from_slice(&[7u8; 32]).unwrap();
        let pem = secret
            .verifying_key()
            .to_public_key_pem(Default::default())
            .unwrap();
        let (key, _, fp) = parse(&pem).unwrap();
        assert_eq!(fp.len(), 64);
        let digest = Sha256::digest(b"firmware bytes");
        let sig: Signature = secret.sign_prehash(&digest).unwrap();
        let der = sig.to_der();
        assert!(verifies(&key, &digest, &signature(der.as_bytes()).unwrap()));
        assert!(verifies(
            &key,
            &digest,
            &signature(&sig.to_bytes()).unwrap()
        ));
        let other = Sha256::digest(b"tampered bytes");
        assert!(!verifies(&key, &other, &sig));
        assert!(parse("not a key").is_err());
    }
}
