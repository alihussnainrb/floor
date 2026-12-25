//! Idle connections close by themselves, against a real Postgres (`DATABASE_URL`).

use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[sqlx::test(migrations = false)]
async fn a_burst_of_connections_closes_down_to_the_spare_ones(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = options
        .max_connections(6)
        // Only the trimming closes any here.
        .idle_timeout(None)
        .connect_with(connect)
        .await
        .unwrap();
    floor_core::pool::spawn_trim(pool.clone(), 2, Duration::from_millis(50));

    let mut burst = Vec::new();
    for _ in 0..6 {
        burst.push(pool.acquire().await.unwrap());
    }
    // In use, however long: none is closed.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(pool.size(), 6);

    drop(burst);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(pool.size(), 2);

    // And they open again when they're needed.
    let mut again = Vec::new();
    for _ in 0..4 {
        again.push(pool.acquire().await.unwrap());
    }
    assert_eq!(pool.size(), 4);
}
