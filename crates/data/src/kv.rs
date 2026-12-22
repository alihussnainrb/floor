//! Durable key-value storage per project, in Floor's Postgres. A project's namespace is its
//! slug. Values are opaque bytes with a content type, up to just under 1 MiB, optionally
//! expiring. For hot, throwaway data use the project's Valkey cache instead.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use floor::api::{KvKey, KvNamespace, KvPage, KvPrefix};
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
    let written = put_if(s, slug, key, value, content_type, ttl, Expect::Anything).await?;
    Ok(written.expect("an unconditional write always writes"))
}

/// What a conditional write needs the key to hold first. An expired key that the sweeper
/// hasn't removed yet counts as absent.
#[derive(Debug, Clone, Copy)]
pub enum Expect<'a> {
    Anything,
    /// Set if absent (`kv_set_nx`): a lock, a dedupe marker, a first writer.
    Absent,
    /// Compare and set (`kv_cas`): only over exactly this value.
    Value(&'a [u8]),
}

fn check_value(value: &[u8], content_type: &str, ttl: Option<i64>) -> Result<()> {
    if value.len() > MAX_VALUE_BYTES {
        return Err(Error::invalid(format!(
            "KV values are at most {MAX_VALUE_BYTES} bytes; use blob storage for files"
        )));
    }
    if ttl.is_some_and(|t| !(1..=MAX_TTL).contains(&t)) {
        return Err(Error::invalid(format!("ttl must be 1-{MAX_TTL} seconds")));
    }
    if content_type.len() > 200 {
        return Err(Error::invalid("content type is longer than 200 characters"));
    }
    Ok(())
}

/// Locks the project's usage row for the rest of `tx` (so writes at once are checked one after
/// the other) and checks that writing `size` bytes over `replaced` fits its quotas.
async fn check_quota(
    tx: &mut sqlx::PgConnection,
    project_id: uuid::Uuid,
    replaced: Option<i64>,
    size: usize,
) -> Result<()> {
    sqlx::query("INSERT INTO data.kv_usage (project_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    let (keys, bytes): (i64, i64) =
        sqlx::query_as("SELECT keys, bytes FROM data.kv_usage WHERE project_id = $1 FOR UPDATE")
            .bind(project_id)
            .fetch_one(&mut *tx)
            .await?;
    if replaced.is_none() && keys >= MAX_KEYS {
        return Err(Error::conflict(format!(
            "this project already holds {MAX_KEYS} keys; delete some first"
        )));
    }
    if bytes - replaced.unwrap_or(0) + size as i64 > MAX_PROJECT_BYTES {
        return Err(Error::conflict(
            "this project's KV values would pass 1 GiB; delete some or use blob storage",
        ));
    }
    Ok(())
}

/// The key's row, locked for the rest of `tx`: its value when it's live, and the size of what
/// a write would replace (an expired row still holds its bytes until it's swept).
async fn current(
    tx: &mut sqlx::PgConnection,
    project_id: uuid::Uuid,
    key: &str,
) -> Result<(Option<(Vec<u8>, Option<OffsetDateTime>)>, Option<i64>)> {
    let row: Option<(Vec<u8>, Option<OffsetDateTime>, bool)> = sqlx::query_as(
        "SELECT value, expires_at, (expires_at IS NULL OR expires_at > now())
           FROM data.kv_entries WHERE project_id = $1 AND key = $2 FOR UPDATE",
    )
    .bind(project_id)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await?;
    Ok(match row {
        Some((v, exp, live)) => {
            let size = v.len() as i64;
            (live.then_some((v, exp)), Some(size))
        }
        None => (None, None),
    })
}

/// Writes `value` when the key holds what `expect` says; `None` when it didn't (nothing
/// written). The check and the write are one transaction.
pub async fn put_if(
    s: &DataState,
    slug: &str,
    key: &str,
    value: &[u8],
    content_type: Option<&str>,
    ttl: Option<i64>,
    expect: Expect<'_>,
) -> Result<Option<KvKey>> {
    check_key(key)?;
    let content_type = content_type
        .filter(|c| !c.is_empty())
        .unwrap_or("application/octet-stream");
    check_value(value, content_type, ttl)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let mut tx = s.db.begin().await?;
    // The usage row first, always: every write takes the same locks in the same order.
    sqlx::query("INSERT INTO data.kv_usage (project_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT 1 FROM data.kv_usage WHERE project_id = $1 FOR UPDATE")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    let (live, replaced) = current(&mut tx, project_id, key).await?;
    let ok = match expect {
        Expect::Anything => true,
        Expect::Absent => live.is_none(),
        Expect::Value(v) => live.as_ref().is_some_and(|(cur, _)| cur == v),
    };
    if !ok {
        return Ok(None);
    }
    check_quota(&mut tx, project_id, replaced, value.len()).await?;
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
    Ok(Some(KvKey {
        key: key.to_owned(),
        size: i64::from(size),
        content_type: content_type.to_owned(),
        expires_at,
        updated_at,
    }))
}

/// Deletes the key only while it holds exactly `expected` (the second half of a
/// compare-and-set: release a lock only if it's still yours). Whether it did.
pub async fn delete_if(s: &DataState, slug: &str, key: &str, expected: &[u8]) -> Result<bool> {
    check_key(key)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let done = sqlx::query(
        "DELETE FROM data.kv_entries
          WHERE project_id = $1 AND key = $2 AND value = $3
            AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(project_id)
    .bind(key)
    .bind(expected)
    .execute(&s.db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Adds `by` to the number the key holds (a missing or expired key counts as 0) and returns
/// the new number. The value is kept as JSON text (`42`), so `kv_get_json::<i64>` reads it.
/// `ttl` applies when this creates the key; an existing key keeps its expiry, so a counter with
/// a TTL counts a fixed window. A value that isn't a whole number, or overflow, is a 409.
pub async fn incr(s: &DataState, slug: &str, key: &str, by: i64, ttl: Option<i64>) -> Result<i64> {
    check_key(key)?;
    check_value(b"", "application/json", ttl)?;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO data.kv_usage (project_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT 1 FROM data.kv_usage WHERE project_id = $1 FOR UPDATE")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    let (live, replaced) = current(&mut tx, project_id, key).await?;
    let (old, expires_at) = match &live {
        Some((v, exp)) => {
            let n = std::str::from_utf8(v)
                .ok()
                .and_then(|t| t.trim().parse::<i64>().ok())
                .ok_or_else(|| {
                    Error::conflict(format!("{key:?} holds something other than a whole number"))
                })?;
            (n, *exp)
        }
        None => (
            0,
            ttl.map(|t| OffsetDateTime::now_utc() + Duration::from_secs(t as u64)),
        ),
    };
    let new = old
        .checked_add(by)
        .ok_or_else(|| Error::conflict(format!("{key:?} would overflow a 64-bit number")))?;
    let text = new.to_string();
    check_quota(&mut tx, project_id, replaced, text.len()).await?;
    sqlx::query(
        "INSERT INTO data.kv_entries (project_id, key, value, content_type, expires_at)
         VALUES ($1, $2, $3, 'application/json', $4)
         ON CONFLICT (project_id, key) DO UPDATE
            SET value = EXCLUDED.value, content_type = EXCLUDED.content_type,
                expires_at = EXCLUDED.expires_at, updated_at = now()",
    )
    .bind(project_id)
    .bind(key)
    .bind(text.as_bytes())
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(new)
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

/// The project's live keys by how they start, most keys first: at most 50 groups.
pub async fn prefixes(s: &DataState, slug: &str) -> Result<Vec<KvPrefix>> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT coalesce(substring(key FROM '^[^:/]*[:/]'), ''), count(*),
                sum(octet_length(value))::bigint, count(expires_at)
         FROM data.kv_entries
         WHERE project_id = $1 AND (expires_at IS NULL OR expires_at > now())
         GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 50",
    )
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(prefix, keys, bytes, expiring)| KvPrefix {
            prefix,
            keys,
            bytes,
            expiring,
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
                let c = crate::coord::sweep(&s.db).await?;
                Ok((n + c > 0).then(|| {
                    format!("{n} expired keys removed, {c} expired locks and rate windows")
                }))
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
