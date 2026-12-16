//! Claim codes: short codes operators create ahead of time (printed on device labels).
//! Format `XXXX-XXXX-XXXX` in Crockford base32 (no I, L, O, U), 60 random bits.

use floor::api::{ClaimCode, CreateClaimCodes, CreatedClaimCodes};
use floor_core::{Error, Result, projects};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn generate() -> anyhow::Result<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
    let chars: String = bytes
        .iter()
        .map(|b| ALPHABET[(*b & 31) as usize] as char)
        .collect();
    Ok(format!(
        "{}-{}-{}",
        &chars[0..4],
        &chars[4..8],
        &chars[8..12]
    ))
}

/// Uppercase, drop separators, and fold look-alikes (O→0, I/L→1), so typos on a label match.
pub fn normalize(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

pub fn hash(normalized: &str) -> Vec<u8> {
    Sha256::digest(normalized.as_bytes()).to_vec()
}

/// `K4M…77Q`: enough to tell codes apart on screen without revealing them.
pub fn hint(normalized: &str) -> String {
    if normalized.len() <= 6 {
        return normalized.to_owned();
    }
    format!(
        "{}…{}",
        &normalized[..3],
        &normalized[normalized.len() - 3..]
    )
}

#[derive(sqlx::FromRow)]
struct CodeRow {
    id: Uuid,
    hint: String,
    label: String,
    auto_approve: bool,
    max_uses: Option<i32>,
    uses: i32,
    created_by: String,
    created_at: OffsetDateTime,
    expires_at: Option<OffsetDateTime>,
    group_id: Option<Uuid>,
    org_id: Option<Uuid>,
}

impl From<CodeRow> for ClaimCode {
    fn from(r: CodeRow) -> Self {
        Self {
            id: r.id,
            hint: r.hint,
            label: r.label,
            auto_approve: r.auto_approve,
            max_uses: r.max_uses,
            uses: r.uses,
            created_by: r.created_by,
            created_at: r.created_at,
            expires_at: r.expires_at,
            group_id: r.group_id,
            org_id: r.org_id,
        }
    }
}

pub async fn list(db: &PgPool, project_slug: &str) -> Result<Vec<ClaimCode>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<CodeRow> = sqlx::query_as(
        "SELECT id, hint, label, auto_approve, max_uses, uses, created_by, created_at, expires_at,
                group_id, org_id
         FROM devices.claim_codes WHERE project_id = $1 ORDER BY created_at DESC",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn create(
    db: &PgPool,
    project_slug: &str,
    input: CreateClaimCodes,
    actor: &str,
) -> Result<CreatedClaimCodes> {
    if !(1..=500).contains(&input.count) {
        return Err(Error::invalid("create between 1 and 500 codes at a time"));
    }
    if input.label.chars().count() > 100 {
        return Err(Error::invalid("label must be at most 100 characters"));
    }
    let max_uses = input.max_uses.unwrap_or(1);
    if max_uses < 1 {
        return Err(Error::invalid("max_uses must be at least 1"));
    }
    let expires_at = input
        .expires_in_days
        .map(|d| OffsetDateTime::now_utc() + Duration::days(i64::from(d)));
    let project_id = projects::id_for_slug(db, project_slug).await?;
    if let Some(group) = input.group_id {
        crate::provisioning::code_group(db, project_id, group).await?;
    }
    // A group's codes admit into it; the group decides, not the code.
    let auto_approve = input.auto_approve || input.group_id.is_some();
    let org_id = match input
        .org
        .as_deref()
        .map(str::trim)
        .filter(|o| !o.is_empty())
    {
        Some(o) => Some(crate::registry::org_id(db, project_id, o).await?),
        None => None,
    };

    let mut tx = db.begin().await?;
    let mut codes = Vec::with_capacity(input.count as usize);
    let mut created = Vec::with_capacity(input.count as usize);
    for _ in 0..input.count {
        let code = generate()?;
        let normalized = normalize(&code);
        let row: CodeRow = sqlx::query_as(
            "INSERT INTO devices.claim_codes
                (id, project_id, code_hash, hint, label, auto_approve, max_uses, created_by,
                 expires_at, group_id, org_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             RETURNING id, hint, label, auto_approve, max_uses, uses, created_by, created_at,
                       expires_at, group_id, org_id",
        )
        .bind(Uuid::now_v7())
        .bind(project_id)
        .bind(hash(&normalized))
        .bind(hint(&normalized))
        .bind(input.label.trim())
        .bind(auto_approve)
        .bind(max_uses)
        .bind(actor)
        .bind(expires_at)
        .bind(input.group_id)
        .bind(org_id)
        .fetch_one(&mut *tx)
        .await?;
        codes.push(code);
        created.push(row.into());
    }
    tx.commit().await?;
    tracing::info!(project = %project_slug, count = input.count, "claim codes created");
    Ok(CreatedClaimCodes {
        codes,
        claim_codes: created,
    })
}

pub async fn delete(db: &PgPool, project_slug: &str, id: Uuid) -> Result<()> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let done = sqlx::query("DELETE FROM devices.claim_codes WHERE id = $1 AND project_id = $2")
        .bind(id)
        .bind(project_id)
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("claim code not found"));
    }
    Ok(())
}

/// A pre-registered code a claim presented.
pub(crate) struct Consumed {
    pub id: Uuid,
    pub auto_approve: bool,
    pub group_id: Option<Uuid>,
}

/// Use up one use of a pre-registered code, when it matches one.
pub(crate) async fn consume(
    conn: &mut PgConnection,
    project_id: Uuid,
    normalized: &str,
) -> Result<Option<Consumed>> {
    let row: Option<(Uuid, bool, Option<Uuid>)> = sqlx::query_as(
        "UPDATE devices.claim_codes SET uses = uses + 1
         WHERE code_hash = $1 AND project_id = $2
           AND (max_uses IS NULL OR uses < max_uses)
           AND (expires_at IS NULL OR expires_at > now())
         RETURNING id, auto_approve, group_id",
    )
    .bind(hash(normalized))
    .bind(project_id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(id, auto_approve, group_id)| Consumed {
        id,
        auto_approve,
        group_id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_typable_and_normalise() {
        let code = generate().unwrap();
        assert_eq!(code.len(), 14);
        assert!(
            code.chars()
                .all(|c| c == '-' || ALPHABET.contains(&(c as u8)))
        );
        assert_eq!(normalize("k4m7-o1l9 -77q2"), "K4M7011977Q2");
        assert_eq!(hint("K4M77Q2X9ABC"), "K4M…ABC");
    }
}
