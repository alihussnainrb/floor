//! Coordination for product backends: locks with fencing tokens, and sliding-window rate
//! limits. Both live in Floor's Postgres, beside the project's KV.
//!
//! - **Locks** (`cx.lock`): one holder per name, until its TTL runs out, it lets go, or the
//!   engine connection that took it goes away. Every acquisition gets a fencing token that only
//!   grows, so whatever the holder acts on can refuse a holder that lost its lock while paused.
//! - **Rate limits** (`cx.rate_limit`): at most `limit` hits per `window` per key, counted in a
//!   sliding window (the previous fixed window weighted by how much still overlaps). A denied
//!   hit isn't counted, so a caller that backs off gets through as soon as the window allows.

use std::time::Duration;

use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

/// The longest a lock is held without renewing.
pub const MAX_LOCK_TTL: Duration = Duration::from_secs(3600);
/// The shortest TTL: shorter than this and a renewal can't keep up with Postgres.
pub const MIN_LOCK_TTL: Duration = Duration::from_millis(500);
/// The longest a backend waits for a lock in one call (the link answers within 30 s).
pub const MAX_LOCK_WAIT: Duration = Duration::from_secs(25);
/// Rate-limit windows: 100 ms to a day.
pub const MIN_WINDOW_MS: u64 = 100;
pub const MAX_WINDOW_MS: u64 = 86_400_000;

fn check_name(what: &str, name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
        return Err(Error::invalid(format!(
            "{what} names are 1-512 bytes with no control characters"
        )));
    }
    Ok(())
}

fn check_ttl(ttl: Duration) -> Result<()> {
    if ttl < MIN_LOCK_TTL || ttl > MAX_LOCK_TTL {
        return Err(Error::invalid("a lock's ttl is 500 ms to 1 hour"));
    }
    Ok(())
}

/// Takes `name` for `holder` if nobody holds it (or the last holder's TTL ran out): its fencing
/// token, or `None` when it's held. Not reentrant: a holder asking again gets `None`.
pub async fn try_lock(
    db: &PgPool,
    project_id: Uuid,
    name: &str,
    holder: &str,
    ttl: Duration,
) -> Result<Option<i64>> {
    check_name("lock", name)?;
    check_ttl(ttl)?;
    let token: Option<i64> = sqlx::query_scalar(
        "INSERT INTO data.locks (project_id, name, holder, token, expires_at)
         VALUES ($1, $2, $3, nextval('data.lock_tokens'), now() + make_interval(secs => $4))
         ON CONFLICT (project_id, name) DO UPDATE
            SET holder = EXCLUDED.holder, token = EXCLUDED.token,
                expires_at = EXCLUDED.expires_at, acquired_at = now()
          WHERE data.locks.expires_at <= now()
         RETURNING token",
    )
    .bind(project_id)
    .bind(name)
    .bind(holder)
    .bind(ttl.as_secs_f64())
    .fetch_optional(db)
    .await?;
    if token.is_some() {
        metrics::counter!("floor_locks_total", "outcome" => "acquired").increment(1);
    }
    Ok(token)
}

/// [`try_lock`], trying again until `wait` has passed: 25 ms between tries at first, doubling
/// to 500 ms, with jitter so waiters don't move in step.
pub async fn lock(
    db: &PgPool,
    project_id: Uuid,
    name: &str,
    holder: &str,
    ttl: Duration,
    wait: Duration,
) -> Result<Option<i64>> {
    let wait = wait.min(MAX_LOCK_WAIT);
    let deadline = tokio::time::Instant::now() + wait;
    let mut pause = Duration::from_millis(25);
    loop {
        if let Some(t) = try_lock(db, project_id, name, holder, ttl).await? {
            return Ok(Some(t));
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            metrics::counter!("floor_locks_total", "outcome" => "busy").increment(1);
            return Ok(None);
        }
        let mut b = [0u8; 1];
        let _ = getrandom::fill(&mut b);
        let jitter = Duration::from_millis(u64::from(b[0]) % 25);
        tokio::time::sleep((pause + jitter).min(deadline - now)).await;
        pause = (pause * 2).min(Duration::from_millis(500));
    }
}

/// Extends the lock while `token` still holds it, even past its TTL if nobody took it since.
/// Whether it did: `false` means it's lost, and the holder must stop acting on it.
pub async fn renew(
    db: &PgPool,
    project_id: Uuid,
    name: &str,
    token: i64,
    ttl: Duration,
) -> Result<bool> {
    check_name("lock", name)?;
    check_ttl(ttl)?;
    let done = sqlx::query(
        "UPDATE data.locks SET expires_at = now() + make_interval(secs => $4)
          WHERE project_id = $1 AND name = $2 AND token = $3",
    )
    .bind(project_id)
    .bind(name)
    .bind(token)
    .bind(ttl.as_secs_f64())
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        metrics::counter!("floor_locks_total", "outcome" => "lost").increment(1);
    }
    Ok(done.rows_affected() > 0)
}

/// Lets go of the lock if `token` still holds it. Whether it did.
pub async fn unlock(db: &PgPool, project_id: Uuid, name: &str, token: i64) -> Result<bool> {
    check_name("lock", name)?;
    let done =
        sqlx::query("DELETE FROM data.locks WHERE project_id = $1 AND name = $2 AND token = $3")
            .bind(project_id)
            .bind(name)
            .bind(token)
            .execute(db)
            .await?;
    Ok(done.rows_affected() > 0)
}

/// Every lock `holder` has: its engine connection closed.
pub async fn unlock_holder(db: &PgPool, holder: &str) -> Result<u64> {
    let done = sqlx::query("DELETE FROM data.locks WHERE holder = $1")
        .bind(holder)
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

/// Locks held by engine connections of an earlier floord (`engine:<boot>:…`, not `boot`):
/// those connections are all gone.
pub async fn unlock_stale_engines(db: &PgPool, boot: &str) -> Result<u64> {
    let done = sqlx::query(
        "DELETE FROM data.locks WHERE holder LIKE 'engine:%' AND holder NOT LIKE $1 || ':%'",
    )
    .bind(format!("engine:{boot}"))
    .execute(db)
    .await?;
    Ok(done.rows_affected())
}

/// A rate-limit decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RateDecision {
    pub allowed: bool,
    /// Hits still allowed in the sliding window after this one.
    pub remaining: u64,
    /// When it's denied, how long until `cost` more would be allowed (ms); 0 when allowed.
    pub retry_after_ms: u64,
    pub limit: u64,
}

/// One hit of `cost` against `limit` per `window_ms` for `key`. Hits on one key are decided one
/// at a time (the window's row is locked), so concurrent callers can't overshoot the limit.
pub async fn rate_limit(
    db: &PgPool,
    project_id: Uuid,
    key: &str,
    limit: u64,
    window_ms: u64,
    cost: u64,
) -> Result<RateDecision> {
    check_name("rate limit", key)?;
    if !(MIN_WINDOW_MS..=MAX_WINDOW_MS).contains(&window_ms) {
        return Err(Error::invalid("a rate limit's window is 100 ms to 1 day"));
    }
    if limit == 0 || limit > 1_000_000_000 {
        return Err(Error::invalid("a rate limit is 1 to 1,000,000,000 hits"));
    }
    if cost == 0 || cost > limit {
        return Err(Error::invalid("a hit costs 1 to the limit"));
    }
    let now_ms = time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
    let now_ms = i64::try_from(now_ms).unwrap_or(i64::MAX);
    let window = window_ms as i64;
    let cur = now_ms - now_ms.rem_euclid(window);
    let prev = cur - window;
    let mut tx = db.begin().await?;
    // The current window's row, locked: decisions on this key wait for each other here.
    let cur_hits: i64 = sqlx::query_scalar(
        "INSERT INTO data.rate_limits (project_id, key, window_ms, window_start, expires_at)
         VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))
         ON CONFLICT (project_id, key, window_ms, window_start)
            DO UPDATE SET hits = data.rate_limits.hits
         RETURNING hits",
    )
    .bind(project_id)
    .bind(key)
    .bind(window)
    .bind(cur)
    .bind((2 * window) as f64 / 1000.0)
    .fetch_one(&mut *tx)
    .await?;
    let prev_hits: i64 = sqlx::query_scalar(
        "SELECT hits FROM data.rate_limits
          WHERE project_id = $1 AND key = $2 AND window_ms = $3 AND window_start = $4",
    )
    .bind(project_id)
    .bind(key)
    .bind(window)
    .bind(prev)
    .fetch_optional(&mut *tx)
    .await?
    .unwrap_or(0);
    let d = decide(
        limit,
        window_ms,
        (now_ms - cur) as u64,
        prev_hits.max(0) as u64,
        cur_hits.max(0) as u64,
        cost,
    );
    if d.allowed {
        sqlx::query(
            "UPDATE data.rate_limits SET hits = hits + $5
              WHERE project_id = $1 AND key = $2 AND window_ms = $3 AND window_start = $4",
        )
        .bind(project_id)
        .bind(key)
        .bind(window)
        .bind(cur)
        .bind(cost as i64)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    metrics::counter!("floor_rate_limits_total", "outcome" => if d.allowed { "allowed" } else { "denied" })
        .increment(1);
    Ok(d)
}

/// The sliding-window arithmetic: `elapsed` ms into the current window, which has `cur` hits;
/// the previous one had `prev`.
fn decide(limit: u64, window: u64, elapsed: u64, prev: u64, cur: u64, cost: u64) -> RateDecision {
    let overlap = 1.0 - (elapsed as f64 / window as f64);
    let used = prev as f64 * overlap + cur as f64;
    let allowed = used + cost as f64 <= limit as f64;
    let after = if allowed { used + cost as f64 } else { used };
    let remaining = (limit as f64 - after).max(0.0).floor() as u64;
    let retry_after_ms = if allowed {
        0
    } else if cur + cost <= limit && prev > 0 {
        // The previous window's share shrinks as time passes: wait until enough has.
        let need = (limit - cur - cost) as f64 / prev as f64; // the overlap that fits
        let at = (1.0 - need) * window as f64;
        (at - elapsed as f64).max(1.0).ceil() as u64
    } else {
        // Not even the current window alone fits: the next window, which starts with this
        // one as its previous.
        let to_next = window - elapsed;
        let need = if cur == 0 {
            0.0
        } else {
            (1.0 - (limit.saturating_sub(cost)) as f64 / cur as f64).max(0.0)
        };
        to_next + (need * window as f64).ceil() as u64
    };
    RateDecision {
        allowed,
        remaining,
        retry_after_ms,
        limit,
    }
}

/// Removes locks and rate-limit windows that ran out.
pub async fn sweep(db: &PgPool) -> Result<u64> {
    let a = sqlx::query("DELETE FROM data.locks WHERE expires_at <= now() - interval '1 minute'")
        .execute(db)
        .await?
        .rows_affected();
    let b = sqlx::query("DELETE FROM data.rate_limits WHERE expires_at <= now()")
        .execute(db)
        .await?
        .rows_affected();
    Ok(a + b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_key_is_allowed() {
        let d = decide(10, 1000, 0, 0, 0, 1);
        assert!(d.allowed);
        assert_eq!(d.remaining, 9);
        assert_eq!(d.retry_after_ms, 0);
    }

    #[test]
    fn the_previous_window_weighs_by_its_overlap() {
        // Halfway in: 10 last window count as 5.
        let d = decide(10, 1000, 500, 10, 4, 1);
        assert!(d.allowed);
        assert_eq!(d.remaining, 0);
        let d = decide(10, 1000, 500, 10, 5, 1);
        assert!(!d.allowed);
        // 5 + 1 fits once the old share is 4: overlap 0.4, at 600 ms.
        assert_eq!(d.retry_after_ms, 100);
    }

    #[test]
    fn a_full_window_waits_for_the_next() {
        let d = decide(10, 1000, 250, 0, 10, 1);
        assert!(!d.allowed);
        // 750 ms to the next window, where 10 old hits must shrink to 9: 10 % of it.
        assert_eq!(d.retry_after_ms, 850);
    }
}
