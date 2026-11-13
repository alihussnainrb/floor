//! Map keys: what a product puts in its map's URLs. A key is `ilm_<s|b|p>_<32 characters>`,
//! kept only as its SHA-256. Server keys are for a product's backend; browser keys work only
//! from the sites they name; public keys see only public layers. Every key has its own rate.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Server,
    Browser,
    Public,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::Browser => "browser",
            Self::Public => "public",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "server" => Some(Self::Server),
            "browser" => Some(Self::Browser),
            "public" => Some(Self::Public),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Key {
    pub id: Uuid,
    pub owner: String,
    pub owner_name: String,
    pub name: String,
    pub kind: Kind,
    pub prefix: String,
    #[serde(skip)]
    pub hash: Vec<u8>,
    pub origins: Vec<String>,
    pub allow_no_origin: bool,
    pub rpm: i32,
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub stops_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_used_at: Option<OffsetDateTime>,
}

impl Key {
    pub fn working(&self, now: OffsetDateTime) -> bool {
        self.stops_at.is_none_or(|t| now < t)
    }

    /// Whether this key may be used from where the request says it comes from.
    pub fn allowed_from(&self, origin: &str, referer: &str) -> Result<(), String> {
        if self.kind == Kind::Server {
            if !origin.is_empty() {
                return Err(
                    "A server key cannot be used from a browser. Use a browser key there.".into(),
                );
            }
            return Ok(());
        }
        let mut from = normalise_origin(origin);
        if from.is_empty() && !referer.is_empty() {
            from = normalise_origin(referer);
        }
        if from.is_empty() {
            if self.allow_no_origin {
                return Ok(());
            }
            return Err(
                "This key works only from the sites it names, and this request says no site."
                    .into(),
            );
        }
        if self
            .origins
            .iter()
            .any(|p| p.trim() == "*" || origin_matches(p, &from))
        {
            return Ok(());
        }
        Err(format!("This key does not work from {from}."))
    }
}

const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// A new secret and the prefix shown for it (`ilm_s_AbCd…`).
pub fn new_secret(kind: Kind) -> anyhow::Result<(String, String)> {
    let mut s = format!("ilm_{}_", &kind.as_str()[..1]);
    let mut bytes = [0u8; 64];
    let mut n = 0;
    while n < 32 {
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
        for b in bytes {
            // 62 * 4 = 248: anything above would make some characters likelier than others.
            if b < 248 && n < 32 {
                s.push(ALPHABET[(b % 62) as usize] as char);
                n += 1;
            }
        }
    }
    let prefix = format!("{}…", &s[..10]);
    Ok((s, prefix))
}

pub fn hash(secret: &str) -> Vec<u8> {
    Sha256::digest(secret.as_bytes()).to_vec()
}

pub fn looks_like_key(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 38
        && s.starts_with("ilm_")
        && b[5] == b'_'
        && b[6..].iter().all(|c| ALPHABET.contains(c))
}

/// `https://Example.com:443/path` → `https://example.com`; "" when it is not an origin.
pub fn normalise_origin(s: &str) -> String {
    let Ok(u) = url::Url::parse(s.trim()) else {
        return String::new();
    };
    let Some(host) = u.host_str() else {
        return String::new();
    };
    let scheme = u.scheme().to_ascii_lowercase();
    let mut out = format!("{scheme}://{}", host.to_ascii_lowercase());
    // Url drops the scheme's default port itself.
    if let Some(port) = u.port() {
        out.push_str(&format!(":{port}"));
    }
    out
}

/// `https://app.example.com` or `https://*.example.com` (any one or more labels).
fn origin_matches(pattern: &str, origin: &str) -> bool {
    let p = pattern.trim().trim_end_matches('/').to_ascii_lowercase();
    if p == origin {
        return true;
    }
    if let Some(i) = p.find("://*.") {
        let (scheme, suffix) = (&p[..i], &p[i + 4..]);
        return origin.starts_with(&format!("{scheme}://"))
            && origin.ends_with(suffix)
            && origin.len() > scheme.len() + 3 + suffix.len();
    }
    false
}

/// A token bucket per key: `rpm` a minute on average, with bursts of a quarter of that (at
/// least 60).
struct Limiter {
    interval: Duration,
    tolerance: Duration,
    /// When the bucket is next empty (GCRA's theoretical arrival time).
    tat: Instant,
}

impl Limiter {
    fn new(rpm: i32) -> Self {
        let rpm = rpm.max(1) as u64;
        let interval = Duration::from_nanos(60_000_000_000 / rpm);
        let burst = (rpm / 4).max(60);
        Self {
            interval,
            tolerance: interval * (burst as u32 - 1),
            tat: Instant::now(),
        }
    }

    fn allow(&mut self, now: Instant) -> Result<(), Duration> {
        let tat = self.tat.max(now);
        let ahead = tat - now;
        if ahead > self.tolerance {
            return Err(ahead - self.tolerance);
        }
        self.tat = tat + self.interval;
        Ok(())
    }
}

#[derive(Default)]
struct Loaded {
    by_hash: HashMap<Vec<u8>, Arc<Key>>,
    limiters: HashMap<Uuid, (i32, Limiter)>,
}

/// Every key, in memory, looked up by hash on each request.
#[derive(Default, Clone)]
pub struct KeyCache {
    inner: Arc<RwLock<Loaded>>,
}

pub(crate) const KEY_COLUMNS: &str = "k.id, k.owner, o.name, k.name, k.kind, k.prefix, k.hash, \
    k.origins, k.allow_no_origin, k.rpm, k.created_by, k.created_at, k.stops_at, k.last_used_at";

type KeyRow = (
    Uuid,
    String,
    String,
    String,
    String,
    String,
    Vec<u8>,
    Vec<String>,
    bool,
    i32,
    String,
    OffsetDateTime,
    Option<OffsetDateTime>,
    Option<OffsetDateTime>,
);

pub(crate) fn key_from_row(r: KeyRow) -> Key {
    Key {
        id: r.0,
        owner: r.1,
        owner_name: r.2,
        name: r.3,
        kind: Kind::parse(&r.4).unwrap_or(Kind::Public),
        prefix: r.5,
        hash: r.6,
        origins: r.7,
        allow_no_origin: r.8,
        rpm: r.9,
        created_by: r.10,
        created_at: r.11,
        stops_at: r.12,
        last_used_at: r.13,
    }
}

pub(crate) async fn all_keys(db: &PgPool) -> sqlx::Result<Vec<Key>> {
    let rows: Vec<KeyRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {KEY_COLUMNS} FROM maps.keys k JOIN maps.owners o ON o.id = k.owner \
         ORDER BY o.name, k.created_at"
    )))
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(key_from_row).collect())
}

impl KeyCache {
    pub async fn load(&self, db: &PgPool) -> sqlx::Result<()> {
        let keys = all_keys(db).await?;
        let mut g = self.inner.write().expect("keys lock");
        let mut limiters = std::mem::take(&mut g.limiters);
        g.by_hash = keys
            .iter()
            .map(|k| (k.hash.clone(), Arc::new(k.clone())))
            .collect();
        g.limiters = keys
            .iter()
            .map(|k| match limiters.remove(&k.id) {
                Some((rpm, l)) if rpm == k.rpm => (k.id, (rpm, l)),
                _ => (k.id, (k.rpm, Limiter::new(k.rpm))),
            })
            .collect();
        Ok(())
    }

    pub fn lookup(&self, secret: &str, now: OffsetDateTime) -> Option<Arc<Key>> {
        if !looks_like_key(secret) {
            return None;
        }
        let g = self.inner.read().expect("keys lock");
        g.by_hash
            .get(&hash(secret))
            .filter(|k| k.working(now))
            .cloned()
    }

    /// Whether key `id` still works (not revoked, not past its rotation's grace day).
    pub fn still_works(&self, id: Uuid, now: OffsetDateTime) -> bool {
        self.inner
            .read()
            .expect("keys lock")
            .by_hash
            .values()
            .any(|k| k.id == id && k.working(now))
    }

    /// Ok, or how long until the key may be used again.
    pub fn allow(&self, key: &Key) -> Result<(), Duration> {
        let mut g = self.inner.write().expect("keys lock");
        match g.limiters.get_mut(&key.id) {
            Some((_, l)) => l.allow(Instant::now()),
            None => Ok(()),
        }
    }
}

/// What a request was for, counted per key and day.
pub mod class {
    pub const STYLE: &str = "style";
    pub const TILES: &str = "tiles";
    pub const FONTS: &str = "fonts";
    pub const THINGS: &str = "things";
    pub const FEATURES: &str = "features";
    pub const LIVE: &str = "live";
    pub const SEARCH: &str = "search";
    pub const ROUTE: &str = "route";
    pub const DATA: &str = "data";
    pub const WRITE: &str = "write";
}

#[derive(Default)]
struct Counts {
    count: i64,
    errors: i64,
    limited: i64,
}

#[derive(Default)]
struct Open {
    counts: HashMap<(Uuid, time::Date, &'static str), Counts>,
    seen: HashMap<Uuid, OffsetDateTime>,
}

/// Usage counted in memory and written once a minute.
#[derive(Default, Clone)]
pub struct Usage {
    inner: Arc<std::sync::Mutex<Open>>,
}

impl Usage {
    pub fn record(&self, key: Uuid, class: &'static str, status: u16, now: OffsetDateTime) {
        let mut g = self.inner.lock().expect("usage lock");
        let c = g.counts.entry((key, now.date(), class)).or_default();
        c.count += 1;
        match status {
            429 => c.limited += 1,
            400.. => c.errors += 1,
            _ => {}
        }
        g.seen.insert(key, now);
    }

    pub async fn flush(&self, db: &PgPool) -> sqlx::Result<()> {
        let open = std::mem::take(&mut *self.inner.lock().expect("usage lock"));
        if open.counts.is_empty() && open.seen.is_empty() {
            return Ok(());
        }
        let mut ids = Vec::new();
        let mut days = Vec::new();
        let mut classes = Vec::new();
        let (mut counts, mut errors, mut limited) = (Vec::new(), Vec::new(), Vec::new());
        for ((id, day, class), c) in &open.counts {
            ids.push(*id);
            days.push(*day);
            classes.push(class.to_string());
            counts.push(c.count);
            errors.push(c.errors);
            limited.push(c.limited);
        }
        let (seen_ids, seen_at): (Vec<Uuid>, Vec<OffsetDateTime>) =
            open.seen.iter().map(|(k, v)| (*k, *v)).unzip();
        let res = async {
            let mut tx = db.begin().await?;
            // A key deleted since is skipped rather than failing the rest.
            sqlx::query(
                "INSERT INTO maps.usage_daily (key_id, day, class, count, errors, limited)
                 SELECT u.* FROM unnest($1::uuid[], $2::date[], $3::text[], $4::int8[], $5::int8[], $6::int8[])
                        AS u(key_id, day, class, count, errors, limited)
                 WHERE EXISTS (SELECT 1 FROM maps.keys k WHERE k.id = u.key_id)
                 ON CONFLICT (key_id, day, class) DO UPDATE SET
                     count = maps.usage_daily.count + excluded.count,
                     errors = maps.usage_daily.errors + excluded.errors,
                     limited = maps.usage_daily.limited + excluded.limited",
            )
            .bind(&ids)
            .bind(&days)
            .bind(&classes)
            .bind(&counts)
            .bind(&errors)
            .bind(&limited)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE maps.keys k SET last_used_at = greatest(coalesce(k.last_used_at, s.at), s.at)
                   FROM unnest($1::uuid[], $2::timestamptz[]) AS s(id, at) WHERE k.id = s.id",
            )
            .bind(&seen_ids)
            .bind(&seen_at)
            .execute(&mut *tx)
            .await?;
            tx.commit().await
        }
        .await;
        if res.is_err() {
            // Keep the counts for the next flush.
            let mut g = self.inner.lock().expect("usage lock");
            for (k, c) in open.counts {
                let cur = g.counts.entry(k).or_default();
                cur.count += c.count;
                cur.errors += c.errors;
                cur.limited += c.limited;
            }
            for (id, t) in open.seen {
                let cur = g.seen.entry(id).or_insert(t);
                if t > *cur {
                    *cur = t;
                }
            }
        }
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(kind: Kind, origins: &[&str], allow_no_origin: bool) -> Key {
        Key {
            id: Uuid::nil(),
            owner: "traffic".into(),
            owner_name: "Smart Traffic".into(),
            name: "test".into(),
            kind,
            prefix: String::new(),
            hash: vec![],
            origins: origins.iter().map(|s| s.to_string()).collect(),
            allow_no_origin,
            rpm: 60,
            created_by: "test".into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            stops_at: None,
            last_used_at: None,
        }
    }

    #[test]
    fn secrets_look_like_keys() {
        for kind in [Kind::Server, Kind::Browser, Kind::Public] {
            let (s, prefix) = new_secret(kind).unwrap();
            assert!(looks_like_key(&s), "{s}");
            assert!(s.starts_with(&format!("ilm_{}_", &kind.as_str()[..1])));
            assert_eq!(prefix, format!("{}…", &s[..10]));
        }
        assert!(!looks_like_key("ilm_s_short"));
        assert!(!looks_like_key(&format!("ilm_s_{}", "!".repeat(32))));
    }

    #[test]
    fn origins() {
        assert_eq!(
            normalise_origin("HTTPS://App.Example.com:443/x"),
            "https://app.example.com"
        );
        assert_eq!(
            normalise_origin("http://localhost:5173"),
            "http://localhost:5173"
        );
        assert_eq!(normalise_origin("not a url"), "");
        let b = key(
            Kind::Browser,
            &["https://*.inlights.ai", "http://localhost:5173"],
            false,
        );
        assert!(b.allowed_from("https://traffic.inlights.ai", "").is_ok());
        assert!(b.allowed_from("https://inlights.ai", "").is_err());
        assert!(b.allowed_from("", "http://localhost:5173/map").is_ok());
        assert!(b.allowed_from("", "").is_err());
        assert!(key(Kind::Browser, &[], true).allowed_from("", "").is_ok());
        let s = key(Kind::Server, &[], false);
        assert!(s.allowed_from("", "").is_ok());
        assert!(s.allowed_from("https://x.com", "").is_err());
    }

    #[test]
    fn limiter_allows_a_burst_then_its_rate() {
        let mut l = Limiter::new(60);
        let t = Instant::now();
        for _ in 0..60 {
            assert!(l.allow(t).is_ok());
        }
        let wait = l.allow(t).unwrap_err();
        assert!(wait <= Duration::from_secs(1), "{wait:?}");
        assert!(l.allow(t + Duration::from_secs(1)).is_ok());
    }
}
