//! What each project uses, counted where it happens and kept for billing. Counting is a map
//! update in memory (no database call on the hot path); floord writes the counts to
//! `billing.usage` every minute with [`flush`], one row per project, day and meter.
//!
//! Meters are named in `billing/prices.toml` (floord): a meter nobody prices is still counted,
//! so a price can be added later for usage already seen.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use sqlx::PgPool;
use time::OffsetDateTime;

/// Functions run for the project: each trigger delivered to its backend.
pub const FUNCTION_CALLS: &str = "function_calls";
/// Messages its devices sent over MQTT.
pub const DEVICE_MESSAGES: &str = "device_messages";
/// Messages sent to its apps' realtime subscribers.
pub const REALTIME_MESSAGES: &str = "realtime_messages";

fn counts() -> &'static Mutex<HashMap<(String, &'static str), i64>> {
    static COUNTS: OnceLock<Mutex<HashMap<(String, &'static str), i64>>> = OnceLock::new();
    COUNTS.get_or_init(Default::default)
}

/// Counts `n` of `meter` for `project` (its slug).
pub fn add(project: &str, meter: &'static str, n: i64) {
    if n <= 0 || project.is_empty() {
        return;
    }
    let mut map = counts().lock().expect("meter lock");
    match map.get_mut(&(project.to_owned(), meter)) {
        Some(v) => *v += n,
        None => {
            map.insert((project.to_owned(), meter), n);
        }
    }
}

/// Takes what was counted since the last call.
pub fn take() -> Vec<(String, &'static str, i64)> {
    let mut map = counts().lock().expect("meter lock");
    map.drain().map(|((p, m), n)| (p, m, n)).collect()
}

/// Writes what was counted to `billing.usage`, added to today's row (UTC). On failure the
/// counts go back, to be written next time.
pub async fn flush(db: &PgPool) -> crate::Result<usize> {
    let rows = take();
    if rows.is_empty() {
        return Ok(0);
    }
    let day = OffsetDateTime::now_utc().date();
    let (projects, meters, counts): (Vec<String>, Vec<String>, Vec<i64>) = rows.iter().fold(
        (Vec::new(), Vec::new(), Vec::new()),
        |(mut p, mut m, mut c), (project, meter, n)| {
            p.push(project.clone());
            m.push((*meter).to_owned());
            c.push(*n);
            (p, m, c)
        },
    );
    let written = sqlx::query(
        "INSERT INTO billing.usage (project, day, meter, quantity)
         SELECT u.project, $1, u.meter, u.n FROM unnest($2::text[], $3::text[], $4::bigint[]) AS u(project, meter, n)
         ON CONFLICT (project, day, meter) DO UPDATE SET quantity = billing.usage.quantity + EXCLUDED.quantity",
    )
    .bind(day)
    .bind(&projects)
    .bind(&meters)
    .bind(&counts)
    .execute(db)
    .await;
    match written {
        Ok(_) => Ok(rows.len()),
        Err(e) => {
            for (p, m, n) in rows {
                add(&p, m, n);
            }
            Err(e.into())
        }
    }
}

/// Records a level for today (devices, database and file bytes): the day keeps its highest.
pub async fn level(db: &PgPool, project: &str, meter: &str, value: i64) -> crate::Result<()> {
    sqlx::query(
        "INSERT INTO billing.usage (project, day, meter, quantity) VALUES ($1, $2, $3, $4)
         ON CONFLICT (project, day, meter) DO UPDATE SET quantity = greatest(billing.usage.quantity, EXCLUDED.quantity)",
    )
    .bind(project)
    .bind(OffsetDateTime::now_utc().date())
    .bind(meter)
    .bind(value)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_add_up_and_take_empties() {
        add("t-meter", FUNCTION_CALLS, 2);
        add("t-meter", FUNCTION_CALLS, 3);
        add("t-meter", DEVICE_MESSAGES, 0);
        let got: Vec<_> = take()
            .into_iter()
            .filter(|(p, _, _)| p == "t-meter")
            .collect();
        assert_eq!(got, vec![("t-meter".to_owned(), FUNCTION_CALLS, 5)]);
        assert!(take().into_iter().all(|(p, _, _)| p != "t-meter"));
    }
}
