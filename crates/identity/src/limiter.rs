//! Throttle: at most `MAX_FAILURES` attempts per email, and `MAX_PER_ADDRESS` per client
//! address, within `WINDOW`. Kept in Postgres (`identity.limits`), so a restart doesn't clear
//! it and the admin panel can see and reset it. An attempt counts when it *starts* (and is
//! forgiven when it succeeds), so parallel requests can't all slip in before the first failure
//! is recorded.

use std::time::Duration;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use floor::api::{RateLimit, RateLimits};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::IdentityState;
use crate::auth::Principal;
use crate::early_access::super_admin;

pub const MAX_FAILURES: u32 = 10;
/// Spraying one password across many emails from one address.
pub const MAX_PER_ADDRESS: u32 = 50;
const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Successful sign-ins that give an attempt back, per key and window. Past it, successes
/// count like any attempt: an attacker with one good account can't keep resetting the
/// address's count by signing in between guesses.
pub const MAX_FORGIVEN: u32 = 20;

/// The window as a Postgres interval.
fn window() -> String {
    format!("{} seconds", WINDOW.as_secs())
}

#[derive(Debug, Clone)]
pub struct LoginLimiter {
    db: PgPool,
}

impl LoginLimiter {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Count an attempt for `key`, or refuse it when `max` were already counted in the window.
    pub async fn begin(&self, key: &str, max: u32) -> Result<()> {
        let count: i64 = sqlx::query_scalar(
            "INSERT INTO identity.limits AS l (key, count, window_start) VALUES ($1, 1, now())
             ON CONFLICT (key) DO UPDATE
                SET count = CASE WHEN l.window_start < now() - $2::interval THEN 1 ELSE l.count + 1 END,
                    forgiven = CASE WHEN l.window_start < now() - $2::interval THEN 0 ELSE l.forgiven END,
                    window_start = CASE WHEN l.window_start < now() - $2::interval THEN now() ELSE l.window_start END
              RETURNING count::bigint",
        )
        .bind(key)
        .bind(window())
        .fetch_one(&self.db)
        .await?;
        if count > i64::from(max) {
            return Err(Error::TooManyRequests(
                "too many requests; try again in 15 minutes".into(),
            ));
        }
        Ok(())
    }

    /// Give back one attempt (it succeeded), up to [`MAX_FORGIVEN`] in a window.
    pub async fn release(&self, key: &str) {
        // Best effort: this must never fail a sign-in.
        let _ = sqlx::query(
            "UPDATE identity.limits SET count = GREATEST(count - 1, 0), forgiven = forgiven + 1
              WHERE key = $1 AND forgiven < $2 AND window_start >= now() - $3::interval",
        )
        .bind(key)
        .bind(i32::try_from(MAX_FORGIVEN).unwrap_or(i32::MAX))
        .bind(window())
        .execute(&self.db)
        .await;
    }

    pub async fn clear(&self, key: &str) {
        let _ = sqlx::query("DELETE FROM identity.limits WHERE key = $1")
            .bind(key)
            .execute(&self.db)
            .await;
    }
}

/// Super admins: what is throttled right now, and resetting it (a locked-out person is let
/// back in without a restart).
pub fn operator_router(state: IdentityState) -> Router {
    Router::new()
        .route("/limits", get(list))
        .route("/limits/reset", post(reset))
        .with_state(state)
}

async fn list(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<RateLimits>> {
    super_admin(&p)?;
    let rows: Vec<(String, i32, OffsetDateTime)> = sqlx::query_as(
        "SELECT key, count, window_start FROM identity.limits
          ORDER BY window_start DESC LIMIT 500",
    )
    .fetch_all(&s.db)
    .await?;
    let now = OffsetDateTime::now_utc();
    Ok(Json(RateLimits {
        limits: rows
            .into_iter()
            .map(|(key, count, window_start)| {
                let left = window_start + time::Duration::seconds(WINDOW.as_secs() as i64) - now;
                RateLimit {
                    key,
                    count: i64::from(count),
                    window_start,
                    seconds_left: left.whole_seconds().max(0),
                }
            })
            .collect(),
    }))
}

#[derive(Deserialize, Default)]
struct Reset {
    /// One key (`ip:…`, an email, `ask:…`); every key when left out.
    #[serde(default)]
    key: Option<String>,
}

async fn reset(
    State(s): State<IdentityState>,
    Extension(p): Extension<Principal>,
    Json(body): Json<Reset>,
) -> Result<Json<Value>> {
    super_admin(&p)?;
    let cleared = match &body.key {
        Some(k) => sqlx::query("DELETE FROM identity.limits WHERE key = $1")
            .bind(k)
            .execute(&s.db)
            .await?
            .rows_affected(),
        None => sqlx::query("DELETE FROM identity.limits")
            .execute(&s.db)
            .await?
            .rows_affected(),
    };
    Ok(Json(json!({ "cleared": cleared })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use floor_core::MIGRATOR;

    #[sqlx::test(migrator = "MIGRATOR")]
    async fn attempts_count_when_they_start(db: PgPool) {
        let l = LoginLimiter::new(db);
        for _ in 0..MAX_FAILURES {
            assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_ok());
        }
        // The next one is refused even though none of the others has finished yet.
        assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_err());
        assert!(l.begin("b@x.pk", MAX_FAILURES).await.is_ok());
        l.clear("a@x.pk").await;
        assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_ok());
    }

    #[sqlx::test(migrator = "MIGRATOR")]
    async fn successes_forgive_only_so_many(db: PgPool) {
        let l = LoginLimiter::new(db);
        // Guess, then sign in with a good account, over and over: forgiven only so often.
        let mut allowed = 0;
        for _ in 0..200 {
            if l.begin("ip:1", 10).await.is_err() {
                break;
            }
            allowed += 1;
            l.release("ip:1").await;
        }
        assert_eq!(allowed, MAX_FORGIVEN + 10);
    }

    #[sqlx::test(migrator = "MIGRATOR")]
    async fn a_window_that_passed_starts_over(db: PgPool) {
        let l = LoginLimiter::new(db.clone());
        for _ in 0..MAX_FAILURES {
            assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_ok());
        }
        assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_err());
        // Fifteen minutes later the count is 1 again.
        sqlx::query("UPDATE identity.limits SET window_start = now() - interval '16 minutes'")
            .execute(&db)
            .await
            .unwrap();
        assert!(l.begin("a@x.pk", MAX_FAILURES).await.is_ok());
    }
}
