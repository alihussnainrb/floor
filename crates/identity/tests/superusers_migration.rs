//! The migration that copies operators into `identity.superusers`, against a real Postgres
//! (`DATABASE_URL`, see crates/core/tests/api.rs). A fresh database has no operators, so the
//! test adds some after the migrations ran, then runs the migration's copy steps again.

use floor_core::MIGRATOR;
use sqlx::PgPool;
use uuid::Uuid;

/// id, email, status, has a password, GitHub id, copied from.
type SuperRow = (Uuid, String, String, bool, Option<String>, Option<Uuid>);

const MIGRATION: &str = include_str!("../../../migrations/20261219000001_superusers.sql");

/// The migration's statements from "Copy today's operators" on.
fn copy_steps() -> &'static str {
    let at = MIGRATION
        .find("-- Copy today's operators.")
        .expect("the copy steps are marked");
    &MIGRATION[at..]
}

async fn user(db: &PgPool, email: &str, operator: bool, status: &str, password: bool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.users (id, email, name, operator, status, password_hash)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(email)
    .bind(email.split('@').next().unwrap())
    .bind(operator)
    .bind(status)
    .bind(password.then_some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA"))
    .execute(db)
    .await
    .unwrap();
    id
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn operators_become_super_users(db: PgPool) {
    let floor_org: Uuid = sqlx::query_scalar("SELECT id FROM identity.orgs WHERE slug = 'floor'")
        .fetch_one(&db)
        .await
        .unwrap();

    let ali = user(&db, "ali@floor.example.com", true, "active", true).await;
    let invited = user(&db, "new@floor.example.com", true, "invited", false).await;
    let passkey_only = user(&db, "keys@floor.example.com", true, "active", false).await;
    let customer = user(
        &db,
        "ahmed@lahoretransit.example.com",
        false,
        "active",
        true,
    )
    .await;

    sqlx::query(
        "INSERT INTO identity.passkeys (id, user_id, credential_id, public_key, name)
         VALUES ($1, $2, '\\x0102', '\\x04', 'MacBook'), ($3, $4, '\\x0304', '\\x04', 'Customer key')",
    )
    .bind(Uuid::now_v7())
    .bind(passkey_only)
    .bind(Uuid::now_v7())
    .bind(customer)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO identity.external_accounts (provider, subject, user_id, login)
         VALUES ('github', '1001', $1, 'ali-gh')",
    )
    .bind(ali)
    .execute(&db)
    .await
    .unwrap();

    sqlx::raw_sql(copy_steps()).execute(&db).await.unwrap();

    let rows: Vec<SuperRow> = sqlx::query_as(
        "SELECT id, email, status, password_hash IS NOT NULL, github_id, migrated_from_user
           FROM identity.superusers ORDER BY email",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3, "only operators are copied: {rows:?}");
    let by = |email: &str| rows.iter().find(|r| r.1 == email).unwrap().clone();

    let a = by("ali@floor.example.com");
    assert_eq!((a.0, a.2.as_str(), a.3), (ali, "active", true));
    assert_eq!(a.4.as_deref(), Some("1001"));
    assert_eq!(a.5, Some(ali));

    let i = by("new@floor.example.com");
    assert_eq!((i.0, i.2.as_str(), i.3), (invited, "invited", false));

    let k = by("keys@floor.example.com");
    assert_eq!((k.2.as_str(), k.3), ("active", false));
    let keys: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT superuser_id, name FROM identity.superuser_passkeys")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(keys, vec![(passkey_only, "MacBook".to_string())]);

    // Their own accounts stay, now in Floor's own team; the customer is untouched.
    let accounts: Vec<(Uuid, bool, Option<Uuid>, Option<String>)> =
        sqlx::query_as("SELECT id, customer, org_id, team_role FROM identity.users ORDER BY email")
            .fetch_all(&db)
            .await
            .unwrap();
    for (id, is_customer, org, role) in accounts {
        if id == customer {
            assert_eq!((is_customer, org, role), (false, None, None));
        } else {
            assert!(is_customer);
            assert_eq!(org, Some(floor_org));
            assert_eq!(role.as_deref(), Some("owner"));
        }
    }
}

#[sqlx::test(migrator = "MIGRATOR")]
async fn limits_hold(db: PgPool) {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO identity.superusers (id, email, name) VALUES ($1, 'x@floor.example.com', 'X')",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap();
    // A token without an expiry, or longer than 90 days, is refused.
    let days: [Option<i32>; 2] = [None, Some(91)];
    for (n, days) in days.into_iter().enumerate() {
        let r = sqlx::query(
            "INSERT INTO identity.superuser_tokens (id, superuser_id, name, prefix, token_hash, scope, expires_at)
             VALUES ($1, $2, 'ci', 'fsa_abcd', $3, 'read', now() + make_interval(days => $4))",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(vec![n as u8])
        .bind(days)
        .execute(&db)
        .await;
        assert!(r.is_err(), "{days:?}");
    }
    // A session longer than 12 hours is refused.
    let r = sqlx::query(
        "INSERT INTO identity.superuser_sessions (id, superuser_id, token_hash, expires_at)
         VALUES ($1, $2, '\\x01', now() + interval '13 hours')",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .execute(&db)
    .await;
    assert!(r.is_err());
}
