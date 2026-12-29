//! The copy of the projects' files, against a real S3-compatible store (Garage in CI). Needs two
//! buckets of its own, `S3_BACKUP_BUCKETS`, besides what data.rs needs; without them it does
//! nothing.

use floor_core::SecretBox;
use floor_data::blob::{self, BlobConfig};
use floor_data::files_backup::{restore, run, run_with, status};
use floor_data::{DataConfig, DataState};
use sqlx::PgPool;
use time::Duration;

static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

const MIB: usize = 1024 * 1024;

/// floord's state with the files in `bucket`, copied to `copies` when given.
fn state(db: &PgPool, bucket: &str, copies: Option<&str>) -> DataState {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
    let (endpoint, id, secret) = (
        env("S3_ENDPOINT"),
        env("S3_ACCESS_KEY_ID"),
        env("S3_SECRET_ACCESS_KEY"),
    );
    let region = std::env::var("S3_REGION").unwrap_or_else(|_| "auto".into());
    let at = |bucket| BlobConfig {
        endpoint: &endpoint,
        public_endpoint: None,
        region: &region,
        bucket,
        access_key_id: &id,
        secret_access_key: &secret,
        path_style: true,
        provider: "test",
    };
    DataState::new(
        db.clone(),
        SecretBox::from_base64("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=").unwrap(),
        DataConfig {
            postgres_url: &std::env::var("DATABASE_URL").expect("DATABASE_URL"),
            postgres_host: None,
            valkey_url: None,
            valkey_host: None,
            blob: Some(at(bucket)),
            backup_repository: None,
            files_backup: copies.map(|c| (at(c), "files")),
        },
    )
    .unwrap()
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn files_are_copied_checked_and_restored(db: PgPool) {
    let Ok(buckets) = std::env::var("S3_BACKUP_BUCKETS") else {
        return;
    };
    let (files, copies) = buckets.split_once(' ').expect("two buckets");
    let s = state(&db, files, Some(copies));
    // The bucket of copies, as if it were a project's files.
    let there = state(&db, copies, None);
    let now = Duration::ZERO;
    let note = async |slack| run_with(&s, slack).await.unwrap().unwrap();

    // Sizes around a piece's and an upload part's, and names that sort and escape in odd ways.
    let all: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("a/b.txt", b"a secret sentence".to_vec()),
        ("a-b.txt", bytes(10)),
        ("a b+c/\u{e9} %20&?#.txt", bytes(1000)),
        ("piece", bytes(MIB)),
        ("piece+1", bytes(MIB + 1)),
        ("parts", bytes(17 * MIB + 7)),
    ];
    for (key, body) in &all {
        blob::put_bytes(&s, "p1", key, body.clone(), "text/x-odd")
            .await
            .unwrap();
    }
    assert!(status(&s).await.unwrap().unwrap().complete_at.is_none());
    assert_eq!(
        note(now).await,
        "7 files, 7 copied, 0 deleted, 0 copies read back"
    );
    let st = status(&s).await.unwrap().unwrap();
    assert!(
        st.ok && st.complete_at.is_some() && st.files == Some(7),
        "{st:?}"
    );
    let copy = blob::get_bytes(&there, "files", "p1/a/b.txt")
        .await
        .unwrap();
    let copy = copy.expect("a copy").body;
    assert!(!copy.windows(6).any(|w| w == b"secret"));

    // Nothing changed: nothing is copied, and what is there is read back.
    assert_eq!(
        note(now).await,
        "7 files, 0 copied, 0 deleted, 7 copies read back"
    );
    // What is so new that it may have changed while it was read is copied once more.
    assert_eq!(
        run(&s).await.unwrap().unwrap(),
        "7 files, 7 copied, 0 deleted, 0 copies read back"
    );

    // One changed, without changing size, and one deleted.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    blob::put_bytes(&s, "p1", "a-b.txt", b"0123456789".to_vec(), "text/x-odd")
        .await
        .unwrap();
    blob::delete_prefix(&s, "p1", "empty").await.unwrap();
    assert_eq!(
        note(now).await,
        "6 files, 1 copied, 1 deleted, 5 copies read back"
    );

    // A copy that rotted, with the right size: found, and made again.
    let len = copy.len();
    blob::put_bytes(&there, "files", "p1/a/b.txt", vec![7; len], "x")
        .await
        .unwrap();
    let e = run_with(&s, now).await.unwrap_err();
    assert!(!status(&s).await.unwrap().unwrap().ok, "{e:?}");
    assert_eq!(
        note(now).await,
        "6 files, 1 copied, 0 deleted, 5 copies read back"
    );

    // Blob storage lost everything: the copies stay, and bring it all back.
    blob::delete_prefix(&s, "p1", "p").await.unwrap();
    blob::delete_prefix(&s, "p1", "a").await.unwrap();
    run_with(&s, now).await.unwrap_err();
    let error = status(&s).await.unwrap().unwrap().error.unwrap();
    assert!(error.contains("6 of 6 files are gone"), "{error}");
    assert_eq!(restore(&s, |_| {}).await.unwrap(), 6);
    assert_eq!(restore(&s, |_| {}).await.unwrap(), 0);
    for (key, body) in all.iter().skip(1) {
        let o = blob::get_bytes(&s, "p1", key).await.unwrap().expect(key);
        let want = if *key == "a-b.txt" {
            b"0123456789"
        } else {
            &body[..]
        };
        assert!(o.body == want, "{key}");
        assert_eq!(o.content_type.as_deref(), Some("text/x-odd"), "{key}");
    }
    note(now).await;
    let held = "SELECT held_since IS NOT NULL FROM data.files_backup";
    assert!(
        !sqlx::query_scalar::<_, bool>(held)
            .fetch_one(&db)
            .await
            .unwrap()
    );

    // Gone for a week, they were meant to go.
    blob::delete_prefix(&s, "p1", "p").await.unwrap();
    blob::delete_prefix(&s, "p1", "a").await.unwrap();
    run_with(&s, now).await.unwrap_err();
    sqlx::query("UPDATE data.files_backup SET held_since = held_since - interval '8 days'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(
        note(now).await,
        "0 files, 0 copied, 6 deleted, 0 copies read back"
    );
    assert_eq!(
        note(now).await,
        "0 files, 0 copied, 0 deleted, 0 copies read back"
    );
}
