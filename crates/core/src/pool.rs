//! Closing Postgres connections nobody needs. Each one is a process of about 5 MB on the server,
//! and a pool gives out its connections in turn: the few queries floord's own workers make every
//! second are enough to keep every connection a busy moment opened, for good.

use std::time::Duration;

use sqlx::PgPool;

/// How often to look at how many connections are idle.
pub const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Looks between closing: a connection is unneeded when it was idle at every one of them.
const LOOKS: u32 = 15;

/// Keep `spare` idle connections open, and close the rest once they've been idle together for
/// 15 looks (15 s at [`LOOK_EVERY`]). More open again, up to the pool's own limit, when they're needed.
pub fn spawn_trim(pool: PgPool, spare: usize, look_every: Duration) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(look_every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while !pool.is_closed() {
            let mut unneeded = usize::MAX;
            for _ in 0..LOOKS {
                tick.tick().await;
                unneeded = unneeded.min(pool.num_idle());
            }
            close(&pool, unneeded.saturating_sub(spare)).await;
        }
    });
}

async fn close(pool: &PgPool, n: usize) {
    for _ in 0..n {
        // Only an idle one: a pool that got busy meanwhile has none to give.
        let Some(conn) = pool.try_acquire() else {
            return;
        };
        if let Err(e) = conn.close().await {
            tracing::debug!(error = %e, "closing an idle Postgres connection failed");
        }
    }
}
