use floor::api::SecretInfo;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::crypto::{Sealed, SecretBox};
use crate::error::{Error, Result};
use crate::{projects, validate};

#[derive(sqlx::FromRow)]
struct SecretRow {
    name: String,
    version: i32,
    updated_at: OffsetDateTime,
}

impl From<SecretRow> for SecretInfo {
    fn from(r: SecretRow) -> Self {
        Self {
            name: r.name,
            version: r.version,
            updated_at: r.updated_at,
        }
    }
}

/// Create or replace a secret; each replacement bumps `version`.
pub async fn put(
    db: &PgPool,
    sb: &SecretBox,
    slug: &str,
    name: &str,
    value: &str,
) -> Result<SecretInfo> {
    validate::secret_name(name)?;
    if value.len() > validate::MAX_SECRET_BYTES {
        return Err(Error::invalid(format!(
            "secret value is larger than {} bytes",
            validate::MAX_SECRET_BYTES
        )));
    }
    let project_id = projects::id_for_slug(db, slug).await?;
    let sealed = sb.seal(project_id, name, value.as_bytes())?;
    let row: SecretRow = sqlx::query_as(
        "INSERT INTO core.secrets (project_id, name, key_id, ciphertext)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (project_id, name) DO UPDATE
            SET key_id = EXCLUDED.key_id,
                ciphertext = EXCLUDED.ciphertext,
                version = core.secrets.version + 1,
                updated_at = now()
         RETURNING name, version, updated_at",
    )
    .bind(project_id)
    .bind(name)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .fetch_one(db)
    .await?;
    tracing::info!(%slug, %name, version = row.version, "secret written");
    Ok(row.into())
}

pub async fn list(db: &PgPool, slug: &str) -> Result<Vec<SecretInfo>> {
    let project_id = projects::id_for_slug(db, slug).await?;
    let rows: Vec<SecretRow> = sqlx::query_as(
        "SELECT name, version, updated_at FROM core.secrets
         WHERE project_id = $1 ORDER BY name",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn delete(db: &PgPool, slug: &str, name: &str) -> Result<()> {
    let project_id = projects::id_for_slug(db, slug).await?;
    let done = sqlx::query("DELETE FROM core.secrets WHERE project_id = $1 AND name = $2")
        .bind(project_id)
        .bind(name)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("secret {name:?} not found")));
    }
    tracing::info!(%slug, %name, "secret deleted");
    Ok(())
}

/// Decrypt a secret for use inside Floor (workers runtime, notify providers). Never exposed
/// over the admin API.
pub async fn reveal(
    db: &PgPool,
    sb: &SecretBox,
    project_id: Uuid,
    name: &str,
) -> Result<Option<String>> {
    let row: Option<(i16, Vec<u8>)> = sqlx::query_as(
        "SELECT key_id, ciphertext FROM core.secrets WHERE project_id = $1 AND name = $2",
    )
    .bind(project_id)
    .bind(name)
    .fetch_optional(db)
    .await?;
    let Some((key_id, bytes)) = row else {
        return Ok(None);
    };
    let plain = sb.open(project_id, name, &Sealed { key_id, bytes })?;
    let value =
        String::from_utf8(plain).map_err(|e| anyhow::anyhow!("secret is not utf-8: {e}"))?;
    Ok(Some(value))
}
