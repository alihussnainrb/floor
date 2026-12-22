//! A Valkey user per project, allowed only keys and pub/sub channels under `<project>:` and no
//! admin or dangerous commands (FLUSHALL, KEYS, CONFIG, …).
//!
//! Valkey keeps ACL users in memory, so floord re-applies every project's user at startup and
//! every minute; a Valkey restart heals itself.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use floor::api::{Cache, CacheServer, Connection};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use redis::AsyncConnectionConfig;
use redis::aio::MultiplexedConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataState;
use crate::sql::password;

const SEAL_NAME: &str = "data:cache";
const RECONCILE_EVERY: Duration = Duration::from_secs(60);

#[derive(sqlx::FromRow)]
struct Row {
    project_id: Uuid,
    project: String,
    username: String,
    key_id: i16,
    password: Vec<u8>,
    created_at: OffsetDateTime,
    created_by: String,
    password_rotated_at: Option<OffsetDateTime>,
}

macro_rules! select_rows {
    ($tail:literal) => {
        concat!(
            "SELECT c.project_id, p.slug AS project, c.username, c.key_id, c.password,
                    c.created_at, c.created_by, c.password_rotated_at
             FROM data.caches c JOIN core.projects p ON p.id = c.project_id ",
            $tail
        )
    };
}

fn prefix(project: &str) -> String {
    format!("{project}:")
}

impl Row {
    fn into_api(self, host: &str, clients: Option<i64>, present: Option<bool>) -> Cache {
        Cache {
            key_prefix: prefix(&self.project),
            project: self.project,
            username: self.username,
            host: host.to_owned(),
            clients,
            present,
            created_at: self.created_at,
            created_by: self.created_by,
            password_rotated_at: self.password_rotated_at,
        }
    }

    fn password(&self, s: &DataState) -> Result<String> {
        let sealed = Sealed {
            key_id: self.key_id,
            bytes: self.password.clone(),
        };
        String::from_utf8(s.secrets.open(self.project_id, SEAL_NAME, &sealed)?)
            .map_err(|e| Error::Internal(e.into()))
    }
}

fn valkey_err(e: redis::RedisError) -> Error {
    Error::Internal(anyhow::Error::from(e).context("talking to Valkey"))
}

async fn connect(s: &DataState) -> Result<MultiplexedConnection> {
    let client = s
        .valkey
        .as_ref()
        .ok_or_else(|| Error::conflict("project caches are off: floord has no data.valkey_url"))?;
    let cfg = AsyncConnectionConfig::new()
        .set_connection_timeout(Some(Duration::from_secs(3)))
        .set_response_timeout(Some(Duration::from_secs(5)));
    client
        .get_multiplexed_async_connection_with_config(&cfg)
        .await
        .map_err(valkey_err)
}

/// Create or reset the user so it has exactly Floor's rules and this password.
async fn apply(
    conn: &mut MultiplexedConnection,
    username: &str,
    project: &str,
    pw: &str,
) -> Result<()> {
    let p = prefix(project);
    redis::cmd("ACL")
        .arg("SETUSER")
        .arg(username)
        .arg("reset")
        .arg("on")
        .arg(format!(">{pw}"))
        .arg(format!("~{p}*"))
        .arg("resetchannels")
        .arg(format!("&{p}*"))
        .arg("+@all")
        .arg("-@admin")
        .arg("-@dangerous")
        // Commands that name no key aren't filtered by the key pattern, so these would list
        // other projects' key and channel names. (SCAN without MATCH still can: see
        // docs/data.md; a project that needs isolation from that gets its own Valkey.)
        .arg("-randomkey")
        .arg("-pubsub|channels")
        .arg("-pubsub|numpat")
        .arg("-pubsub|shardchannels")
        // Functions and the script cache belong to the whole server, whatever keys they touch:
        // a project could read, replace or drop another's. EVAL and EVALSHA stay, and they only
        // reach the project's own keys.
        .arg("-function")
        .arg("-fcall")
        .arg("-fcall_ro")
        .arg("-script|flush")
        .arg("-script|kill")
        .query_async::<()>(conn)
        .await
        .map_err(valkey_err)
}

async fn row(s: &DataState, slug: &str) -> Result<Row> {
    let row: Option<Row> = sqlx::query_as(select_rows!("WHERE p.slug = $1"))
        .bind(slug)
        .fetch_optional(&s.db)
        .await?;
    match row {
        Some(r) => Ok(r),
        None => {
            projects::id_for_slug(&s.db, slug).await?;
            Err(Error::not_found(format!("project {slug:?} has no cache")))
        }
    }
}

struct Live {
    info: HashMap<String, String>,
    users: HashSet<String>,
    clients: HashMap<String, i64>,
}

async fn live(s: &DataState) -> Result<Live> {
    let mut conn = connect(s).await?;
    let info: String = redis::cmd("INFO")
        .arg("server")
        .arg("memory")
        .arg("clients")
        .query_async(&mut conn)
        .await
        .map_err(valkey_err)?;
    let users: Vec<String> = redis::cmd("ACL")
        .arg("USERS")
        .query_async(&mut conn)
        .await
        .map_err(valkey_err)?;
    let list: String = redis::cmd("CLIENT")
        .arg("LIST")
        .query_async(&mut conn)
        .await
        .map_err(valkey_err)?;
    let mut clients: HashMap<String, i64> = HashMap::new();
    for line in list.lines() {
        if let Some(u) = line
            .split(' ')
            .find_map(|field| field.strip_prefix("user="))
        {
            *clients.entry(u.to_owned()).or_default() += 1;
        }
    }
    Ok(Live {
        info: info
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.to_owned(), v.trim().to_owned()))
            .collect(),
        users: users.into_iter().collect(),
        clients,
    })
}

pub async fn server(s: &DataState) -> Result<CacheServer> {
    let rows: Vec<Row> = sqlx::query_as(select_rows!("ORDER BY p.slug"))
        .fetch_all(&s.db)
        .await?;
    let configured = s.valkey.is_some();
    let live = if configured {
        Some(live(s).await)
    } else {
        None
    };
    let (reachable, error, live) = match live {
        Some(Ok(l)) => (true, None, Some(l)),
        Some(Err(e)) => {
            tracing::warn!(error = %e, "valkey unreachable");
            let why = match e {
                Error::Internal(err) => format!("{err:#}"),
                other => other.to_string(),
            };
            (false, Some(why), None)
        }
        None => (false, None, None),
    };
    let num = |k: &str| {
        live.as_ref()
            .and_then(|l| l.info.get(k))
            .and_then(|v| v.parse::<i64>().ok())
    };
    let version = live.as_ref().and_then(|l| {
        l.info
            .get("valkey_version")
            .or_else(|| l.info.get("redis_version"))
            .cloned()
    });
    Ok(CacheServer {
        configured,
        host: s.valkey_host.clone(),
        reachable,
        error,
        version,
        used_memory_bytes: num("used_memory"),
        max_memory_bytes: num("maxmemory"),
        clients: num("connected_clients"),
        caches: rows
            .into_iter()
            .map(|r| {
                let clients = live
                    .as_ref()
                    .map(|l| l.clients.get(&r.username).copied().unwrap_or(0));
                let present = live.as_ref().map(|l| l.users.contains(&r.username));
                r.into_api(&s.valkey_host, clients, present)
            })
            .collect(),
    })
}

pub async fn get(s: &DataState, slug: &str) -> Result<Cache> {
    let r = row(s, slug).await?;
    let live = live(s).await.ok();
    let clients = live
        .as_ref()
        .map(|l| l.clients.get(&r.username).copied().unwrap_or(0));
    let present = live.as_ref().map(|l| l.users.contains(&r.username));
    Ok(r.into_api(&s.valkey_host, clients, present))
}

pub async fn create(s: &DataState, slug: &str, actor: &str) -> Result<Cache> {
    let _writing = s.cache_writes.lock().await;
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    if slug == "default" {
        return Err(Error::conflict("\"default\" is Valkey's admin user"));
    }
    let mut conn = connect(s).await?;
    let pw = password()?;
    let sealed = s.secrets.seal(project_id, SEAL_NAME, pw.as_bytes())?;
    let inserted = sqlx::query(
        "INSERT INTO data.caches (project_id, username, key_id, password, created_by)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT DO NOTHING",
    )
    .bind(project_id)
    .bind(slug)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(actor)
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "project {slug:?} already has a cache"
        )));
    }
    if let Err(e) = apply(&mut conn, slug, slug, &pw).await {
        let _ = sqlx::query("DELETE FROM data.caches WHERE project_id = $1")
            .bind(project_id)
            .execute(&s.db)
            .await;
        return Err(e);
    }
    tracing::info!(project = %slug, %actor, "cache created");
    get(s, slug).await
}

fn connection(s: &DataState, r: &Row, password: String) -> Connection {
    Connection {
        url: format!("redis://{}:{password}@{}", r.username, s.valkey_host),
        host: s.valkey_host.clone(),
        username: r.username.clone(),
        password,
        namespace: prefix(&r.project),
    }
}

pub async fn reveal(s: &DataState, slug: &str) -> Result<Connection> {
    let r = row(s, slug).await?;
    let pw = r.password(s)?;
    Ok(connection(s, &r, pw))
}

pub async fn rotate_password(s: &DataState, slug: &str, actor: &str) -> Result<Connection> {
    let _writing = s.cache_writes.lock().await;
    let r = row(s, slug).await?;
    let mut conn = connect(s).await?;
    let pw = password()?;
    let sealed = s.secrets.seal(r.project_id, SEAL_NAME, pw.as_bytes())?;
    apply(&mut conn, &r.username, &r.project, &pw).await?;
    sqlx::query(
        "UPDATE data.caches SET key_id = $2, password = $3, password_rotated_at = now()
         WHERE project_id = $1",
    )
    .bind(r.project_id)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .execute(&s.db)
    .await?;
    tracing::info!(project = %slug, %actor, "cache password rotated");
    Ok(connection(s, &r, pw))
}

/// Remove the user (Valkey disconnects its clients) and every key under the project's prefix.
pub async fn delete(s: &DataState, slug: &str, actor: &str) -> Result<()> {
    let _writing = s.cache_writes.lock().await;
    let r = row(s, slug).await?;
    let mut conn = connect(s).await?;
    redis::cmd("ACL")
        .arg("DELUSER")
        .arg(&r.username)
        .query_async::<i64>(&mut conn)
        .await
        .map_err(valkey_err)?;
    let pattern = format!("{}*", prefix(&r.project));
    let mut cursor: u64 = 0;
    let mut removed = 0usize;
    loop {
        let (next, keys): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("MATCH")
            .arg(&pattern)
            .arg("COUNT")
            .arg(1000)
            .query_async(&mut conn)
            .await
            .map_err(valkey_err)?;
        if !keys.is_empty() {
            removed += keys.len();
            redis::cmd("UNLINK")
                .arg(&keys)
                .query_async::<i64>(&mut conn)
                .await
                .map_err(valkey_err)?;
        }
        if next == 0 {
            break;
        }
        cursor = next;
    }
    sqlx::query("DELETE FROM data.caches WHERE project_id = $1")
        .bind(r.project_id)
        .execute(&s.db)
        .await?;
    tracing::warn!(project = %slug, %actor, keys = removed, "cache deleted");
    Ok(())
}

/// Re-apply every project's user; returns how many were applied.
pub async fn reconcile(s: &DataState) -> Result<usize> {
    // Read and apply under the same lock rotation takes, so a rotation can't land in between.
    let _writing = s.cache_writes.lock().await;
    let rows: Vec<Row> = sqlx::query_as(select_rows!("ORDER BY p.slug"))
        .fetch_all(&s.db)
        .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut conn = connect(s).await?;
    for r in &rows {
        apply(&mut conn, &r.username, &r.project, &r.password(s)?).await?;
    }
    Ok(rows.len())
}

/// Count keys per project prefix (`sl:...` counts for `sl`) in one pass over Valkey.
pub async fn count_keys(s: &DataState) -> Result<()> {
    let mut conn = connect(s).await?;
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut cursor: u64 = 0;
    loop {
        let (next, keys): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
            .arg(cursor)
            .arg("COUNT")
            .arg(1000)
            .query_async(&mut conn)
            .await
            .map_err(valkey_err)?;
        for k in keys {
            if let Some(i) = k.iter().position(|&b| b == b':') {
                *counts
                    .entry(String::from_utf8_lossy(&k[..i]).into_owned())
                    .or_default() += 1;
            }
        }
        if next == 0 {
            break;
        }
        cursor = next;
    }
    *s.cache_keys.write().expect("cache keys lock") = Some(counts);
    Ok(())
}

/// Keep Valkey's users in line with Floor's records for as long as floord runs.
pub fn spawn_reconciler(s: DataState) {
    if s.valkey.is_none() {
        return;
    }
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(RECONCILE_EVERY);
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "cache.users", "every minute", async {
                let n = reconcile(&s).await?;
                count_keys(&s).await?;
                Ok(Some(format!("{n} project users applied")))
            })
            .await;
        }
    });
}
