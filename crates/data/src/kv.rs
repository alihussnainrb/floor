//! Durable key-value storage per project, in Floor's Postgres. A project's namespace is its
//! slug. Values are opaque bytes with a content type, up to just under 1 MiB, optionally
//! expiring. For hot, throwaway data use the project's Valkey cache instead.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use floor::api::{KvKey, KvNamespace, KvPage};
use floor_core::{Error, Result, projects};
use time::OffsetDateTime;

use crate::DataState;

pub const MAX_KEY_BYTES: usize = 512;
/// Under floord's 1 MiB request limit.
pub const MAX_VALUE_BYTES: usize = 1024 * 1024 - 4096;
const MAX_TTL: i64 = 10 * 365 * 24 * 3600;
const SWEEP_EVERY: Duration = Duration::from_secs(300);
/// Live keys a project may hold.
pub const MAX_KEYS: i64 = 100_000;
/// Bytes of live values a project may hold (blob storage is for more).
pub const MAX_PROJECT_BYTES: i64 = 1024 * 1024 * 1024;

pub struct Entry {
    pub value: Vec<u8>,
    pub content_type: String,
    pub expires_at: Option<OffsetDateTime>,
}

/// Reads per namespace in the current and the previous minute.
#[derive(Default)]
pub struct Reads(Mutex<HashMap<String, (i64, u64, u64)>>);

impl Reads {
    fn minute() -> i64 {
        OffsetDateTime::now_utc().unix_timestamp() / 60
    }

    fn hit(&self, ns: &str) {
        let now = Self::minute();
        let mut m = self.0.lock().expect("reads lock");
        let e = m.entry(ns.to_owned()).or_insert((now, 0, 0));
        if e.0 != now {
            *e = (now, 0, if e.0 == now - 1 { e.1 } else { 0 });
        }
        e.1 += 1;
    }

    /// Reads in the last full minute.
    pub fn per_minute(&self, ns: &str) -> u64 {
        let now = Self::minute();
        match self.0.lock().expect("reads lock").get(ns) {
            Some(&(m, _, prev)) if m == now => prev,
            Some(&(m, cur, _)) if m == now - 1 => cur,
            _ => 0,
        }
    }
}

fn check_key(key: &str) -> Result<()> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES || key.chars().any(char::is_control) {
        return Err(Error::invalid(format!(
            "KV keys are 1-{MAX_KEY_BYTES} bytes with no control characters"
        )));
    }
    // Keys travel in URL paths, where `.` and `..` segments are resolved away by clients and
    // proxies: such a key could be written but never read back (or would name another).
    if key.split('/').any(|seg| seg == "." || seg == "..") {
        return Err(Error::invalid("KV keys can't have . or .. segments"));
    }
    Ok(())
}

pub async fn get(s: &DataState, slug: &str, key: &str) -> Result<Entry> {
    lookup(s, slug, key)
        .await?
        .ok_or_else(|| Error::not_found(format!("no key {key:?}")))
}

/// The entry, `None` for a missing (or expired) key; an unknown project is an error.
pub async fn lookup(s: &DataState, slug: &str, key: &str) -> Result<Option<Entry>> {
    check_key(key)?;
    let row: Option<(Vec<u8>, String, Option<OffsetDateTime>)> = sqlx::query_as(
        "SELECT e.value, e.content_type, e.expires_at
         FROM data.kv_entries e JOIN core.projects p ON p.id = e.project_id
         WHERE p.slug = $1 AND e.key = $2 AND (e.expires_at IS NULL OR e.expires_at > now())",
    )
    .bind(slug)
    .bind(key)
    .fetch_optional(&s.db)
    .await?;
    s.kv_reads.hit(slug);
    match row {
        Some((value, content_type, expires_at)) => Ok(Some(Entry {
            value,
            content_type,
            expires_at,
        })),
        None => {
            projects::id_for_slug(&s.db, slug).await?;
            Ok(None)
        }
    }
}

pub async fn put(
    s: &DataState,
    slug: &str,
    key: &str,
    value: &[u8],
    content_type: Option<&str>,
    ttl: Option<i64>,
) -> Result<KvKey> {
    check_key(key)?;
    if value.len() > MAX_VALUE_BYTES {
        return Err(Error::invalid(format!(
            "KV values are at most {MAX_VALUE_BYTES} bytes; use blob storage for files"
        )));
    }
    if ttl.is_some_and(|t| !(1..=MAX_TTL).contains(&t)) {
        return Err(Error::invalid(format!("ttl must be 1-{MAX_TTL} seconds")));
    }
    let content_type = content_type
        .filter(|c| !c.is_empty())
        .unwrap_or("application/octet-stream");
    if content_type.len() > 200 {
        return Err(Error::invalid("content type is longer than 200 characters"));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    // Quotas: what the project holds (`data.kv_usage`, kept by a trigger), less what this
    // write replaces. The project's usage row stays locked until the write commits, so writes
    // at once are checked one after the other.
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO data.kv_usage (project_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    let (keys, bytes): (i64, i64) =
        sqlx::query_as("SELECT keys, bytes FROM data.kv_usage WHERE project_id = $1 FOR UPDATE")
            .bind(project_id)
            .fetch_one(&mut *tx)
            .await?;
    let replaced: Option<i64> = sqlx::query_scalar(
        "SELECT octet_length(value)::bigint FROM data.kv_entries WHERE project_id = $1 AND key = $2",
    )
    .bind(project_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    if replaced.is_none() && keys >= MAX_KEYS {
        return Err(Error::conflict(format!(
            "this project already holds {MAX_KEYS} keys; delete some first"
        )));
    }
    if bytes - replaced.unwrap_or(0) + value.len() as i64 > MAX_PROJECT_BYTES {
        return Err(Error::conflict(
            "this project's KV values would pass 1 GiB; delete some or use blob storage",
        ));
    }
    let (size, expires_at, updated_at): (i32, Option<OffsetDateTime>, OffsetDateTime) =
        sqlx::query_as(
            "INSERT INTO data.kv_entries (project_id, key, value, content_type, expires_at)
             VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))
             ON CONFLICT (project_id, key) DO UPDATE
                SET value = EXCLUDED.value, content_type = EXCLUDED.content_type,
                    expires_at = EXCLUDED.expires_at, updated_at = now()
             RETURNING octet_length(value), expires_at, updated_at",
        )
        .bind(project_id)
        .bind(key)
        .bind(value)
        .bind(content_type)
        .bind(ttl.map(|t| t as f64))
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(KvKey {
        key: key.to_owned(),
        size: i64::from(size),
        content_type: content_type.to_owned(),
        expires_at,
        updated_at,
    })
}

/// Deleting a missing key is not an error.
pub async fn delete(s: &DataState, slug: &str, key: &str) -> Result<()> {
    check_key(key)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    sqlx::query("DELETE FROM data.kv_entries WHERE project_id = $1 AND key = $2")
        .bind(project_id)
        .bind(key)
        .execute(&s.db)
        .await?;
    Ok(())
}

pub async fn list(
    s: &DataState,
    slug: &str,
    prefix: Option<&str>,
    after: Option<&str>,
    limit: Option<i64>,
) -> Result<KvPage> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let limit = limit.unwrap_or(100).clamp(1, 1000);
    let rows: Vec<(String, i32, String, Option<OffsetDateTime>, OffsetDateTime)> = sqlx::query_as(
        "SELECT key, octet_length(value), content_type, expires_at, updated_at
         FROM data.kv_entries
         WHERE project_id = $1 AND starts_with(key, $2) AND key > $3
           AND (expires_at IS NULL OR expires_at > now())
         ORDER BY key LIMIT $4",
    )
    .bind(project_id)
    .bind(prefix.unwrap_or(""))
    .bind(after.unwrap_or(""))
    .bind(limit + 1)
    .fetch_all(&s.db)
    .await?;
    let more = rows.len() as i64 > limit;
    let keys: Vec<KvKey> = rows
        .into_iter()
        .take(limit as usize)
        .map(|(key, size, content_type, expires_at, updated_at)| KvKey {
            key,
            size: i64::from(size),
            content_type,
            expires_at,
            updated_at,
        })
        .collect();
    Ok(KvPage {
        next: more.then(|| keys.last().map(|k| k.key.clone())).flatten(),
        keys,
    })
}

/// Every project with durable keys or a cache, with counts.
pub async fn namespaces(s: &DataState) -> Result<Vec<KvNamespace>> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT p.slug, count(e.key), coalesce(sum(octet_length(e.value)), 0)::bigint
         FROM core.projects p
         LEFT JOIN data.kv_entries e
           ON e.project_id = p.id AND (e.expires_at IS NULL OR e.expires_at > now())
         GROUP BY p.slug ORDER BY p.slug",
    )
    .fetch_all(&s.db)
    .await?;
    let cached = s.cache_keys.read().expect("cache keys lock").clone();
    Ok(rows
        .into_iter()
        .map(|(project, keys, bytes)| KvNamespace {
            reads_per_minute: s.kv_reads.per_minute(&project),
            cached_keys: cached
                .as_ref()
                .map(|c| c.get(&project).copied().unwrap_or(0)),
            project,
            keys,
            bytes,
        })
        .collect())
}

/// Remove expired entries (reads already skip them).
pub async fn sweep(s: &DataState) -> Result<u64> {
    let done = sqlx::query("DELETE FROM data.kv_entries WHERE expires_at <= now()")
        .execute(&s.db)
        .await?;
    Ok(done.rows_affected())
}

pub fn spawn_sweeper(s: DataState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "kv.expire", "every 5 min", async {
                let n = sweep(&s).await?;
                Ok((n > 0).then(|| format!("{n} expired keys removed")))
            })
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_report_the_last_full_minute() {
        let r = Reads::default();
        r.hit("sl");
        r.hit("sl");
        // Same minute: the previous minute had none.
        assert_eq!(r.per_minute("sl"), 0);
        assert_eq!(r.per_minute("sac"), 0);
        let now = Reads::minute();
        r.0.lock().unwrap().insert("sl".into(), (now - 1, 5, 0));
        assert_eq!(r.per_minute("sl"), 5);
    }

    #[test]
    fn keys() {
        assert!(check_key("config/poles/SL-0142").is_ok());
        assert!(check_key("").is_err());
        assert!(check_key("a\u{0}b").is_err());
        assert!(check_key(&"k".repeat(513)).is_err());
    }
}
