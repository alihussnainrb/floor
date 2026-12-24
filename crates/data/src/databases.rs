//! A Postgres database and login role per project.
//!
//! The database is named after the project and owned by `<project>_app`, which can do anything
//! inside it and nothing outside: it can't create databases or roles, and every Floor-made
//! database (and Floor's own) refuses connections from other roles.

use std::collections::HashMap;

use floor::api::{
    Connection, CreateDatabase, Database, DatabaseServer, Extension, PlatformDatabase,
    UpdateDatabase,
};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use sqlx::{Connection as _, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataState;
use crate::sql::{exec, ident, literal, password};

/// Extensions Floor installs on request (it runs `CREATE EXTENSION` as the admin role).
pub const EXTENSIONS: &[(&str, &str)] = &[
    ("timescaledb", "TimescaleDB"),
    ("postgis", "PostGIS"),
    ("vector", "pgvector"),
    ("pg_trgm", "pg_trgm (fuzzy text search)"),
    ("pgcrypto", "pgcrypto"),
    ("citext", "citext"),
    ("btree_gist", "btree_gist"),
];

const DEFAULT_CONNECTION_LIMIT: i32 = 20;
/// Half of what the server takes in all (`max_connections` in `deploy/server`): one project
/// must not be able to use them up for the others and floord.
const MAX_CONNECTION_LIMIT: i32 = 100;
/// AEAD context for the sealed password (secret names are UPPER_SNAKE, so this can't clash).
const SEAL_NAME: &str = "data:database";

#[derive(sqlx::FromRow)]
struct Row {
    project_id: Uuid,
    project: String,
    name: String,
    role_name: String,
    extensions: Vec<String>,
    connection_limit: i32,
    key_id: i16,
    password: Vec<u8>,
    created_at: OffsetDateTime,
    created_by: String,
    password_rotated_at: Option<OffsetDateTime>,
}

macro_rules! select_rows {
    ($tail:literal) => {
        concat!(
            "SELECT d.project_id, p.slug AS project, d.name, d.role_name, d.extensions,
                    d.connection_limit, d.key_id, d.password, d.created_at, d.created_by,
                    d.password_rotated_at
             FROM data.databases d JOIN core.projects p ON p.id = d.project_id ",
            $tail
        )
    };
}

#[derive(sqlx::FromRow)]
struct Stats {
    datname: String,
    size_bytes: i64,
    connections: i64,
}

impl Row {
    fn into_api(self, host: &str, stats: Option<&Stats>, reachable: bool) -> Database {
        Database {
            project: self.project,
            name: self.name,
            role: self.role_name,
            host: host.to_owned(),
            extensions: self.extensions,
            connection_limit: self.connection_limit,
            size_bytes: stats.map(|s| s.size_bytes),
            connections: stats.map(|s| s.connections),
            present: reachable.then_some(stats.is_some()),
            created_at: self.created_at,
            created_by: self.created_by,
            password_rotated_at: self.password_rotated_at,
        }
    }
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
            Err(Error::not_found(format!(
                "project {slug:?} has no database"
            )))
        }
    }
}

async fn stats(s: &DataState, names: &[String]) -> Result<Vec<Stats>> {
    Ok(sqlx::query_as(
        "SELECT d.datname::text AS datname, pg_database_size(d.oid) AS size_bytes,
                (SELECT count(*) FROM pg_stat_activity a
                  WHERE a.datid = d.oid AND a.backend_type = 'client backend') AS connections
         FROM pg_database d WHERE d.datname = ANY($1)",
    )
    .bind(names)
    .fetch_all(&s.postgres)
    .await?)
}

/// The server, its installable extensions, and every project database with live figures.
pub async fn server(s: &DataState) -> Result<DatabaseServer> {
    let rows: Vec<Row> = sqlx::query_as(select_rows!("ORDER BY p.slug"))
        .fetch_all(&s.db)
        .await?;
    let platform: Option<PlatformDatabase> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT current_database()::text, pg_database_size(current_database()),
                (SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND backend_type = 'client backend')",
    )
    .fetch_optional(&s.db)
    .await?
    .map(|(name, size_bytes, connections)| PlatformDatabase {
        name,
        size_bytes,
        connections,
    });

    let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    let live = async {
        let (version, max, conns): (String, i64, i64) = sqlx::query_as(
            "SELECT current_setting('server_version'), current_setting('max_connections')::bigint,
                    (SELECT count(*) FROM pg_stat_activity WHERE backend_type = 'client backend')",
        )
        .fetch_one(&s.postgres)
        .await?;
        let available = available_extensions(s).await?;
        let stats = stats(s, &names).await?;
        Result::Ok((version, max, conns, available, stats))
    }
    .await;

    let (reachable, error, version, max, conns, available, stats) = match live {
        Ok((v, m, c, a, st)) => (true, None, Some(v), Some(m), Some(c), a, st),
        Err(e) => {
            tracing::warn!(error = %e, "project database server unreachable");
            let why = match e {
                Error::Internal(err) => format!("{err:#}"),
                other => other.to_string(),
            };
            (false, Some(why), None, None, None, HashMap::new(), vec![])
        }
    };
    let by_name: HashMap<&str, &Stats> = stats.iter().map(|st| (st.datname.as_str(), st)).collect();
    Ok(DatabaseServer {
        host: s.postgres_host.clone(),
        reachable,
        error,
        version,
        connections: conns,
        max_connections: max,
        extensions: EXTENSIONS
            .iter()
            .map(|(name, label)| Extension {
                name: (*name).into(),
                label: (*label).into(),
                version: available.get(*name).cloned(),
            })
            .collect(),
        databases: rows
            .into_iter()
            .map(|r| {
                let st = by_name.get(r.name.as_str()).copied();
                r.into_api(&s.postgres_host, st, reachable)
            })
            .collect(),
        platform,
    })
}

async fn available_extensions(s: &DataState) -> Result<HashMap<String, String>> {
    let names: Vec<&str> = EXTENSIONS.iter().map(|(n, _)| *n).collect();
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT name::text, default_version FROM pg_available_extensions WHERE name = ANY($1)",
    )
    .bind(&names)
    .fetch_all(&s.postgres)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(n, v)| v.map(|v| (n, v)))
        .collect())
}

pub async fn get(s: &DataState, slug: &str) -> Result<Database> {
    let r = row(s, slug).await?;
    let st = stats(s, std::slice::from_ref(&r.name)).await;
    let reachable = st.is_ok();
    let st = st.unwrap_or_default();
    Ok(r.into_api(&s.postgres_host, st.first(), reachable))
}

/// Unique, known and installable extensions, in the order given.
async fn check_extensions(s: &DataState, wanted: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for e in wanted {
        if !EXTENSIONS.iter().any(|(n, _)| n == e) {
            return Err(Error::invalid(format!(
                "Floor doesn't install the extension {e:?}; choose from {}",
                EXTENSIONS
                    .iter()
                    .map(|(n, _)| *n)
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        if !out.contains(e) {
            out.push(e.clone());
        }
    }
    if !out.is_empty() {
        let available = available_extensions(s).await?;
        if let Some(missing) = out.iter().find(|e| !available.contains_key(*e)) {
            return Err(Error::invalid(format!(
                "the extension {missing:?} isn't available on this Postgres server"
            )));
        }
    }
    Ok(out)
}

fn check_limit(limit: i32) -> Result<()> {
    if (1..=MAX_CONNECTION_LIMIT).contains(&limit) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "connection limit must be 1-{MAX_CONNECTION_LIMIT}"
        )))
    }
}

pub async fn create(
    s: &DataState,
    slug: &str,
    input: CreateDatabase,
    actor: &str,
) -> Result<Database> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let limit = input.connection_limit.unwrap_or(DEFAULT_CONNECTION_LIMIT);
    check_limit(limit)?;
    let extensions = check_extensions(s, &input.extensions).await?;
    let name = slug.to_owned();
    let role = format!("{slug}_app");

    let reserved: Vec<String> = sqlx::query_scalar("SELECT current_database()::text")
        .fetch_all(&s.db)
        .await?;
    if ["postgres", "template0", "template1"].contains(&name.as_str()) || reserved.contains(&name) {
        return Err(Error::conflict(format!(
            "{name:?} is reserved on the database server"
        )));
    }
    let (db_taken, role_taken): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM pg_database WHERE datname = $1),
                EXISTS (SELECT 1 FROM pg_roles WHERE rolname = $2)",
    )
    .bind(&name)
    .bind(&role)
    .fetch_one(&s.postgres)
    .await?;
    if db_taken || role_taken {
        return Err(Error::conflict(format!(
            "the server already has a {} named {:?} that Floor didn't create; Floor won't take it over",
            if db_taken { "database" } else { "role" },
            if db_taken { &name } else { &role },
        )));
    }

    let pw = password()?;
    let sealed = s.secrets.seal(project_id, SEAL_NAME, pw.as_bytes())?;
    // The record goes in first, so two requests can't both build the same database.
    let inserted = sqlx::query(
        "INSERT INTO data.databases
            (project_id, name, role_name, extensions, connection_limit, key_id, password, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         ON CONFLICT DO NOTHING",
    )
    .bind(project_id)
    .bind(&name)
    .bind(&role)
    .bind(&extensions)
    .bind(limit)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(actor)
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "project {slug:?} already has a database"
        )));
    }

    if let Err(e) = build(s, &name, &role, &pw, limit, &extensions).await {
        tracing::error!(project = %slug, error = %e, "creating database failed; cleaning up");
        let _ = drop_server_objects(s, &name, &role).await;
        let _ = sqlx::query("DELETE FROM data.databases WHERE project_id = $1")
            .bind(project_id)
            .execute(&s.db)
            .await;
        return Err(e);
    }
    s.database_changed(slug);
    tracing::info!(project = %slug, %actor, ?extensions, "database created");
    get(s, slug).await
}

async fn build(
    s: &DataState,
    name: &str,
    role: &str,
    pw: &str,
    limit: i32,
    extensions: &[String],
) -> Result<()> {
    exec(
        &s.postgres,
        format!(
            "CREATE ROLE {} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT
             NOREPLICATION NOBYPASSRLS CONNECTION LIMIT {limit}",
            ident(role),
            literal(pw)
        ),
    )
    .await?;
    exec(
        &s.postgres,
        format!("CREATE DATABASE {} OWNER {}", ident(name), ident(role)),
    )
    .await?;
    exec(
        &s.postgres,
        format!("REVOKE ALL ON DATABASE {} FROM PUBLIC", ident(name)),
    )
    .await?;
    install_extensions(s, name, extensions).await
}

async fn install_extensions(s: &DataState, name: &str, extensions: &[String]) -> Result<()> {
    if extensions.is_empty() {
        return Ok(());
    }
    // The admin is in a database the project owns: resolve nothing through its schemas, and
    // put extensions in public explicitly.
    let mut conn = PgConnection::connect_with(
        &s.postgres_options
            .clone()
            .database(name)
            .options([("search_path", "pg_catalog")]),
    )
    .await?;
    // An extension's setup script runs as the admin and finds functions in public too. One the
    // project made there with a built-in's name could be picked instead of the built-in: such a
    // database gets no extension, and nobody adds one while the scripts run.
    let mut tx = conn.begin().await?;
    exec(
        &mut *tx,
        "SET LOCAL lock_timeout = '10s'; \
         LOCK TABLE pg_catalog.pg_proc, pg_catalog.pg_operator IN SHARE MODE"
            .into(),
    )
    .await?;
    let shadows: Vec<String> = sqlx::query_scalar(
        "SELECT p.oid::regprocedure::text FROM pg_proc p
          WHERE p.pronamespace = 'public'::regnamespace AND p.proowner <> current_user::regrole
            AND EXISTS (SELECT 1 FROM pg_proc b WHERE b.proname = p.proname
                           AND b.pronamespace = 'pg_catalog'::regnamespace)
          UNION ALL
         SELECT 'operator ' || o.oid::regoperator::text FROM pg_operator o
          WHERE o.oprnamespace = 'public'::regnamespace AND o.oprowner <> current_user::regrole
            AND EXISTS (SELECT 1 FROM pg_operator b WHERE b.oprname = o.oprname
                           AND b.oprnamespace = 'pg_catalog'::regnamespace)
          ORDER BY 1 LIMIT 5",
    )
    .fetch_all(&mut *tx)
    .await?;
    if !shadows.is_empty() {
        return Err(Error::conflict(format!(
            "this database has {} in its public schema, with the name of something built into \
             Postgres; move or rename it before adding an extension",
            shadows.join(", ")
        )));
    }
    for e in extensions {
        exec(
            &mut *tx,
            format!(
                "CREATE EXTENSION IF NOT EXISTS {} WITH SCHEMA public CASCADE",
                ident(e)
            ),
        )
        .await?;
    }
    tx.commit().await?;
    conn.close().await?;
    Ok(())
}

async fn drop_server_objects(s: &DataState, name: &str, role: &str) -> Result<()> {
    exec(
        &s.postgres,
        format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", ident(name)),
    )
    .await?;
    exec(&s.postgres, format!("DROP ROLE IF EXISTS {}", ident(role))).await
}

/// Billing's hold on a database at Free's cap: its app role reads only, or writes again.
/// Changes nothing when the role is already so; when it changes, the role's open sessions end so
/// the app reconnects under the new setting. Returns whether anything changed (`false` too for a
/// project without a database).
pub async fn set_read_only(s: &DataState, slug: &str, on: bool) -> Result<bool> {
    let r = match row(s, slug).await {
        Ok(r) => r,
        Err(Error::NotFound(_)) => return Ok(false),
        Err(e) => return Err(e),
    };
    let now: bool = sqlx::query_scalar(
        "SELECT coalesce('default_transaction_read_only=on' = ANY(rolconfig), false)
           FROM pg_roles WHERE rolname = $1",
    )
    .bind(&r.role_name)
    .fetch_optional(&s.postgres)
    .await?
    .unwrap_or(false);
    if now == on {
        return Ok(false);
    }
    let set = if on {
        "SET default_transaction_read_only = on"
    } else {
        "RESET default_transaction_read_only"
    };
    exec(
        &s.postgres,
        format!("ALTER ROLE {} {set}", ident(&r.role_name)),
    )
    .await?;
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename = $1")
        .bind(&r.role_name)
        .execute(&s.postgres)
        .await?;
    tracing::info!(
        project = slug,
        read_only = on,
        "billing changed a database's writes"
    );
    Ok(true)
}

pub async fn update(s: &DataState, slug: &str, input: UpdateDatabase) -> Result<Database> {
    let r = row(s, slug).await?;
    if let Some(limit) = input.connection_limit {
        check_limit(limit)?;
        exec(
            &s.postgres,
            format!(
                "ALTER ROLE {} CONNECTION LIMIT {limit}",
                ident(&r.role_name)
            ),
        )
        .await?;
        sqlx::query("UPDATE data.databases SET connection_limit = $2 WHERE project_id = $1")
            .bind(r.project_id)
            .bind(limit)
            .execute(&s.db)
            .await?;
    }
    if let Some(add) = input.add_extensions {
        let add = check_extensions(s, &add).await?;
        install_extensions(s, &r.name, &add).await?;
        let mut all = r.extensions.clone();
        all.extend(add.into_iter().filter(|e| !r.extensions.contains(e)));
        sqlx::query("UPDATE data.databases SET extensions = $2 WHERE project_id = $1")
            .bind(r.project_id)
            .bind(&all)
            .execute(&s.db)
            .await?;
    }
    get(s, slug).await
}

fn connection(s: &DataState, r: &Row, password: String) -> Connection {
    Connection {
        url: format!(
            "postgres://{}:{password}@{}/{}",
            r.role_name, s.postgres_host, r.name
        ),
        host: s.postgres_host.clone(),
        username: r.role_name.clone(),
        password,
        namespace: r.name.clone(),
    }
}

/// Connection options for the project's own role in its database. Floor writes into a
/// project's database only as that role: the role owns the database, so anything it can put
/// there (a trigger, a function shadowing a built-in) must never run with admin rights.
pub(crate) fn role_options(
    s: &DataState,
    project_id: Uuid,
    database: &str,
    role: &str,
    key_id: i16,
    sealed_password: Vec<u8>,
) -> Result<sqlx::postgres::PgConnectOptions> {
    let sealed = Sealed {
        key_id,
        bytes: sealed_password,
    };
    let pw = String::from_utf8(s.secrets.open(project_id, SEAL_NAME, &sealed)?)
        .map_err(|e| Error::Internal(e.into()))?;
    Ok(s.postgres_options
        .clone()
        .database(database)
        .username(role)
        .password(&pw)
        // A schema the tenant controls must not decide which functions resolve.
        .options([("search_path", "public")]))
}

/// Connection details, password included (operators and the project's service clients).
pub async fn reveal(s: &DataState, slug: &str) -> Result<Connection> {
    let r = row(s, slug).await?;
    let sealed = Sealed {
        key_id: r.key_id,
        bytes: r.password.clone(),
    };
    let pw = String::from_utf8(s.secrets.open(r.project_id, SEAL_NAME, &sealed)?)
        .map_err(|e| Error::Internal(e.into()))?;
    Ok(connection(s, &r, pw))
}

/// A new password; sessions already open stay open until they disconnect. The project's functions
/// start again with it.
pub async fn rotate_password(s: &DataState, slug: &str, actor: &str) -> Result<Connection> {
    let r = row(s, slug).await?;
    let pw = password()?;
    let sealed = s.secrets.seal(r.project_id, SEAL_NAME, pw.as_bytes())?;
    exec(
        &s.postgres,
        format!(
            "ALTER ROLE {} PASSWORD {}",
            ident(&r.role_name),
            literal(&pw)
        ),
    )
    .await?;
    sqlx::query(
        "UPDATE data.databases SET key_id = $2, password = $3, password_rotated_at = now()
         WHERE project_id = $1",
    )
    .bind(r.project_id)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .execute(&s.db)
    .await?;
    s.database_changed(slug);
    tracing::info!(project = %slug, %actor, "database password rotated");
    Ok(connection(s, &r, pw))
}

/// Drop the database (disconnecting its sessions), its role and Floor's record.
pub async fn delete(s: &DataState, slug: &str, actor: &str) -> Result<()> {
    let r = row(s, slug).await?;
    drop_server_objects(s, &r.name, &r.role_name).await?;
    sqlx::query("DELETE FROM data.databases WHERE project_id = $1")
        .bind(r.project_id)
        .execute(&s.db)
        .await?;
    s.database_changed(slug);
    tracing::warn!(project = %slug, %actor, database = %r.name, "database dropped");
    Ok(())
}
