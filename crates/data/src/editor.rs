//! The console's SQL editor: one statement at a time in a project's own database, as the
//! project's own role (never Floor's admin), with a time limit and a row limit.
//!
//! A read runs in a `READ ONLY` transaction that is always rolled back. A write runs in a
//! transaction that stops before the commit and waits, held here, for the person who ran it to
//! commit or roll it back; after [`HOLD`] it rolls back by itself. Each run is kept for the
//! editor's history ([`history`]) and the audit log gets a line for it.
//!
//! One statement per run, checked by Postgres's own parser (a prepared statement can't hold
//! two), so a `COMMIT;` inside the text can't end the transaction early; transaction control
//! and session settings are refused outright.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use floor::api::{
    PutSavedQuery, SavedQuery, SqlColumn, SqlError, SqlFinished, SqlPending, SqlResult,
    SqlRunRecord, SqlTable, SqlTableColumn,
};
use floor_core::{Error, Result};
use futures_util::TryStreamExt;
use sqlx::postgres::PgConnectOptions;
use sqlx::{
    AssertSqlSafe, Column, Connection, Executor, PgConnection, Row, SqlSafeStr, TypeInfo, ValueRef,
};
use time::OffsetDateTime;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::DataState;
use crate::capped::{self, Over};

/// The longest one statement may run.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// Rows sent back; the rest are counted.
pub const MAX_ROWS: usize = 1_000;
/// How long a write waits for its commit.
pub const HOLD: Duration = Duration::from_secs(60);
/// Characters kept of one value.
const MAX_CELL: usize = 10_000;
const MAX_SQL: usize = 100_000;
/// Writes one project may hold open at once (each holds a connection and its locks).
const MAX_PENDING_PER_PROJECT: usize = 3;
/// The same across Floor: each holds a connection to the project server.
const MAX_PENDING: usize = 32;
/// Statements one project may run at once, so it can't take every place there is.
const MAX_RUNNING_PER_PROJECT: usize = 3;
/// Statements running at once across Floor: each takes a connection to the project server, and up
/// to [`MAX_ANSWER`] of memory.
const MAX_RUNNING: usize = 16;
/// The most a statement's answer may be. Past it the connection is cut: a read keeps the rows it
/// had, a write fails.
const MAX_ANSWER: u64 = 32 * 1024 * 1024;
const KEEP_DAYS: i32 = 30;

/// The writes waiting for a commit, and the gate on how many statements run at once.
#[derive(Default)]
pub struct Editor {
    pending: Mutex<HashMap<Uuid, Held>>,
    /// Statements running now, by project.
    running: std::sync::Mutex<HashMap<String, usize>>,
}

impl Editor {
    /// A place to run one statement in, given back when dropped.
    fn place(self: &Arc<Self>, slug: &str) -> Result<Place> {
        let mut running = self.running.lock().expect("editor lock");
        let mine = running.get(slug).copied().unwrap_or_default();
        if mine >= MAX_RUNNING_PER_PROJECT {
            return Err(Error::TooManyRequests(format!(
                "this project is already running {mine} statements: wait for one to finish"
            )));
        }
        if running.values().sum::<usize>() >= MAX_RUNNING {
            return Err(Error::TooManyRequests(
                "Floor is running a lot of SQL right now: try again in a moment".into(),
            ));
        }
        running.insert(slug.to_owned(), mine + 1);
        Ok(Place {
            editor: self.clone(),
            project: slug.to_owned(),
        })
    }
}

struct Place {
    editor: Arc<Editor>,
    project: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut running = self.editor.running.lock().expect("editor lock");
        match running.get_mut(&self.project) {
            Some(n) if *n > 1 => *n -= 1,
            _ => {
                running.remove(&self.project);
            }
        }
    }
}

struct Held {
    conn: PgConnection,
    project: String,
    actor: String,
    rows_affected: u64,
}

/// Words a statement may not start with: they end or change the transaction or the session.
const REFUSED: &[&str] = &[
    "begin",
    "start",
    "commit",
    "end",
    "rollback",
    "abort",
    "savepoint",
    "release",
    "prepare",
    "set",
    "reset",
    "discard",
    "listen",
    "unlisten",
    "notify",
    "copy",
    "load",
    "checkpoint",
    "vacuum",
    "lock",
    "deallocate",
];

/// The statement's first word, past blanks, comments and opening brackets.
pub fn first_word(sql: &str) -> String {
    let b = sql.as_bytes();
    let mut i = 0;
    loop {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'(') {
            i += 1;
        }
        if b[i..].starts_with(b"--") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            // Postgres nests block comments.
            let mut depth = 0;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else {
            break;
        }
    }
    let start = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    sql[start..i].to_ascii_lowercase()
}

fn check(sql: &str) -> Result<()> {
    if sql.trim().is_empty() {
        return Err(Error::invalid("write a statement first"));
    }
    if sql.len() > MAX_SQL {
        return Err(Error::invalid(
            "a statement can be at most 100,000 characters",
        ));
    }
    let word = first_word(sql);
    if word.is_empty() {
        return Err(Error::invalid("write a statement first"));
    }
    if REFUSED.contains(&word.as_str()) {
        return Err(Error::invalid(format!(
            "{} isn't run here: the editor runs each statement in a transaction of its own, and commits a write only when you say",
            word.to_uppercase()
        )));
    }
    Ok(())
}

/// Postgres's error as the editor shows it, with the line and column it points at.
fn sql_error(e: &sqlx::Error, sql: &str) -> Option<SqlError> {
    let db = e.as_database_error()?;
    let pg = db.try_downcast_ref::<sqlx::postgres::PgDatabaseError>();
    let (line, column) = match pg.and_then(|p| p.position()) {
        Some(sqlx::postgres::PgErrorPosition::Original(at)) => {
            let before: String = sql.chars().take(at.saturating_sub(1)).collect();
            let line = before.matches('\n').count() as u32 + 1;
            let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) as u32 + 1;
            (Some(line), Some(col))
        }
        _ => (None, None),
    };
    let code = db.code().map(|c| c.into_owned());
    let message = if code.as_deref() == Some("57014") {
        format!("Stopped after {} s: it ran too long", TIMEOUT.as_secs())
    } else {
        db.message().to_owned()
    };
    Some(SqlError {
        message,
        code,
        line,
        column,
    })
}

async fn project_options(s: &DataState, slug: &str) -> Result<(Uuid, PgConnectOptions)> {
    let row: Option<(Uuid, String, String, i16, Vec<u8>)> = sqlx::query_as(
        "SELECT d.project_id, d.name, d.role_name, d.key_id, d.password
           FROM data.databases d JOIN core.projects p ON p.id = d.project_id WHERE p.slug = $1",
    )
    .bind(slug)
    .fetch_optional(&s.db)
    .await?;
    let Some((project_id, name, role, key_id, sealed)) = row else {
        floor_core::projects::id_for_slug(&s.db, slug).await?;
        return Err(Error::not_found(format!(
            "project {slug:?} has no database"
        )));
    };
    let opts = crate::databases::role_options(s, project_id, &name, &role, key_id, sealed)?
        .application_name("floor sql editor")
        .statement_cache_capacity(0);
    Ok((project_id, opts))
}

async fn connect(opts: &PgConnectOptions) -> Result<(PgConnection, Over)> {
    let conn = tokio::time::timeout(Duration::from_secs(10), capped::connect(opts, MAX_ANSWER))
        .await
        .map_err(|_| Error::Upstream("the project's database server isn't answering".into()))?
        .map_err(|e| {
            tracing::warn!(error = %e, "sql editor couldn't connect");
            Error::Upstream("couldn't connect to the project's database".into())
        })?;
    Ok(conn)
}

/// Run `sql` and collect what it gives back into `out`: the first [`MAX_ROWS`] rows, the count of
/// the rest.
async fn collect(
    conn: &mut PgConnection,
    sql: &str,
    out: &mut SqlResult,
) -> Result<(), sqlx::Error> {
    let mut stream = sqlx::raw_sql(AssertSqlSafe(sql.to_owned())).fetch_many(&mut *conn);
    while let Some(item) = stream.try_next().await? {
        match item {
            sqlx::Either::Left(done) => out.rows_affected += done.rows_affected(),
            sqlx::Either::Right(row) => {
                if out.columns.is_empty() {
                    out.columns = row
                        .columns()
                        .iter()
                        .map(|c| SqlColumn {
                            name: c.name().to_owned(),
                            type_name: c.type_info().name().to_ascii_lowercase(),
                        })
                        .collect();
                }
                out.row_count += 1;
                if out.rows.len() >= MAX_ROWS {
                    out.truncated = true;
                    continue;
                }
                let mut cells = Vec::with_capacity(row.len());
                for i in 0..row.len() {
                    let v = row.try_get_raw(i)?;
                    cells.push(if v.is_null() {
                        None
                    } else {
                        // The simple protocol answers in text: Postgres's own spelling.
                        let text = v.as_str().map_err(sqlx::Error::Decode)?;
                        Some(if text.len() > MAX_CELL {
                            let mut cut: String = text.chars().take(MAX_CELL).collect();
                            cut.push('…');
                            cut
                        } else {
                            text.to_owned()
                        })
                    });
                }
                out.rows.push(cells);
            }
        }
    }
    // A query's "rows affected" is only its row count; writes (RETURNING or not) keep theirs.
    if matches!(
        first_word(sql).as_str(),
        "select" | "values" | "table" | "show" | "explain"
    ) {
        out.rows_affected = 0;
    }
    Ok(())
}

/// What a statement gave back once it stopped: its rows, or what went wrong. `None` when the
/// connection was lost for no reason of the statement's.
fn stopped(
    ran: std::result::Result<Result<(), sqlx::Error>, tokio::time::error::Elapsed>,
    mut rows: SqlResult,
    over: &Over,
    read: bool,
    sql: &str,
) -> std::result::Result<SqlResult, sqlx::Error> {
    let failed = |message: String, code: Option<&str>| SqlResult {
        error: Some(SqlError {
            message,
            code: code.map(Into::into),
            line: None,
            column: None,
        }),
        ..SqlResult::default()
    };
    match ran {
        Ok(Ok(())) => Ok(rows),
        Err(_) => Ok(failed(
            format!("Stopped after {} s: it ran too long", TIMEOUT.as_secs()),
            Some("57014"),
        )),
        Ok(Err(_)) if over.is() && read && !rows.rows.is_empty() => {
            rows.truncated = true;
            rows.more = true;
            Ok(rows)
        }
        Ok(Err(_)) if over.is() => Ok(failed(
            format!(
                "Stopped: it gave back more than {} MB. Ask for fewer columns, or a part of a long \
                 value with left(…)",
                MAX_ANSWER / 1024 / 1024
            ),
            None,
        )),
        Ok(Err(e)) => match sql_error(&e, sql) {
            Some(err) => Ok(SqlResult {
                error: Some(err),
                ..SqlResult::default()
            }),
            None => Err(e),
        },
    }
}

/// Open a transaction as the project's role, with the time limit, and check `sql` is one
/// statement (Postgres parses it; nothing runs).
async fn begin(conn: &mut PgConnection, sql: &str, read_only: bool) -> Result<(), sqlx::Error> {
    conn.execute(if read_only {
        "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY"
    } else {
        "BEGIN"
    })
    .await?;
    conn.execute(AssertSqlSafe(format!(
        "SET LOCAL statement_timeout = '{}s'; SET LOCAL lock_timeout = '10s'",
        TIMEOUT.as_secs()
    )))
    .await?;
    conn.prepare(AssertSqlSafe(sql.to_owned()).into_sql_str())
        .await?;
    Ok(())
}

/// Run one statement. A read comes back with its rows; a write comes back held, with
/// `pending`, until [`finish`].
pub async fn run(
    s: &DataState,
    slug: &str,
    actor: &str,
    sql: &str,
    write: bool,
) -> Result<SqlResult> {
    check(sql)?;
    let (project_id, opts) = project_options(s, slug).await?;
    if write {
        let pending = s.editor.pending.lock().await;
        if pending.len() >= MAX_PENDING {
            return Err(Error::TooManyRequests(
                "Floor is holding a lot of writes right now: try again in a moment".into(),
            ));
        }
        let held = pending.values().filter(|h| h.project == slug).count();
        if held >= MAX_PENDING_PER_PROJECT {
            return Err(Error::TooManyRequests(format!(
                "{held} writes are already waiting for a commit in this project: commit or roll one back first"
            )));
        }
    }
    let _place = s.editor.place(slug)?;
    let (mut conn, over) = connect(&opts).await?;
    let started = Instant::now();
    let mut rows = SqlResult::default();
    let ran = async {
        begin(&mut conn, sql, !write).await?;
        collect(&mut conn, sql, &mut rows).await
    };
    let ran = tokio::time::timeout(TIMEOUT + Duration::from_secs(5), ran).await;
    let ms = started.elapsed().as_millis().min(i32::MAX as u128) as u64;
    let mode = if write { "write" } else { "read" };
    let mut result = match stopped(ran, rows, &over, !write, sql) {
        Ok(r) => r,
        Err(e) => {
            let _ = conn.close().await;
            return Err(e.into());
        }
    };
    result.ms = ms;

    if !write || result.error.is_some() {
        // A read never commits: roll back and hang up.
        let _ = conn.execute("ROLLBACK").await;
        let _ = conn.close().await;
        let outcome = if result.error.is_some() {
            "error"
        } else {
            "ok"
        };
        let rows = (result.row_count.max(result.rows_affected)) as i64;
        let err = result.error.as_ref().map(|e| e.message.as_str());
        record(
            s, project_id, actor, sql, mode, outcome, rows, ms, err, None,
        )
        .await?;
        return Ok(result);
    }

    // A write waits for its commit, and rolls back by itself after HOLD.
    let id = Uuid::now_v7();
    let expires_at = OffsetDateTime::now_utc() + HOLD;
    s.editor.pending.lock().await.insert(
        id,
        Held {
            conn,
            project: slug.to_owned(),
            actor: actor.to_owned(),
            rows_affected: result.rows_affected,
        },
    );
    let rows = result.rows_affected.max(result.row_count) as i64;
    record(
        s,
        project_id,
        actor,
        sql,
        mode,
        "pending",
        rows,
        ms,
        None,
        Some(id),
    )
    .await?;
    let state = s.clone();
    tokio::spawn(async move {
        tokio::time::sleep(HOLD).await;
        let held = state.editor.pending.lock().await.remove(&id);
        if let Some(mut h) = held {
            let _ = h.conn.execute("ROLLBACK").await;
            let _ = h.conn.close().await;
            let _ = outcome(&state, id, "expired").await;
        }
    });
    result.pending = Some(SqlPending { id, expires_at });
    Ok(result)
}

/// Commit or roll back a held write. Only the person who ran it may.
pub async fn finish(
    s: &DataState,
    slug: &str,
    actor: &str,
    id: Uuid,
    commit: bool,
) -> Result<SqlFinished> {
    let mut held = {
        let mut pending = s.editor.pending.lock().await;
        match pending.get(&id) {
            Some(h) if h.project == slug && h.actor == actor => pending.remove(&id).unwrap(),
            Some(h) if h.project == slug => {
                return Err(Error::forbidden(
                    "only the person who ran this write can commit or roll it back",
                ));
            }
            _ => {
                return Err(Error::not_found(
                    "this write isn't waiting any more: it was committed, rolled back, or rolled back by itself after 60 s",
                ));
            }
        }
    };
    let done = if commit {
        held.conn.execute("COMMIT").await
    } else {
        held.conn.execute("ROLLBACK").await
    };
    let _ = held.conn.close().await;
    match done {
        Ok(_) => {
            let o = if commit { "committed" } else { "rolled_back" };
            outcome(s, id, o).await?;
            Ok(SqlFinished {
                outcome: o.into(),
                rows_affected: held.rows_affected,
            })
        }
        Err(e) => {
            outcome(s, id, "error").await?;
            // A deferred constraint can refuse at the commit.
            Err(Error::conflict(match e.as_database_error() {
                Some(db) => format!(
                    "Postgres refused the commit, so nothing changed: {}",
                    db.message()
                ),
                None => "the commit failed, so nothing changed".into(),
            }))
        }
    }
}

/// The plan Postgres would use, without running the statement.
pub async fn explain(s: &DataState, slug: &str, actor: &str, sql: &str) -> Result<SqlResult> {
    check(sql)?;
    let (project_id, opts) = project_options(s, slug).await?;
    let _place = s.editor.place(slug)?;
    let (mut conn, over) = connect(&opts).await?;
    let started = Instant::now();
    let explained = format!("EXPLAIN (FORMAT TEXT, VERBOSE OFF, COSTS ON) {sql}");
    let mut plan = SqlResult::default();
    let ran = async {
        // Parse the statement alone first: EXPLAIN takes one, but say so in the user's words.
        begin(&mut conn, sql, true).await?;
        collect(&mut conn, &explained, &mut plan).await
    };
    let ran = tokio::time::timeout(TIMEOUT, ran).await;
    let ms = started.elapsed().as_millis() as u64;
    let _ = conn.execute("ROLLBACK").await;
    let _ = conn.close().await;
    let mut result = stopped(ran, plan, &over, true, sql)?;
    result.ms = ms;
    let err = result.error.as_ref().map(|e| e.message.clone());
    let o = if err.is_some() { "error" } else { "ok" };
    record(
        s,
        project_id,
        actor,
        sql,
        "explain",
        o,
        0,
        ms,
        err.as_deref(),
        None,
    )
    .await?;
    Ok(result)
}

/// schema, table, kind, row estimate, size, column, type, nullable, primary key
type SchemaRow = (
    String,
    String,
    String,
    Option<f32>,
    Option<i64>,
    String,
    String,
    bool,
    bool,
);

/// The tables, views and their columns the project's role can see.
///
/// Rows and sizes are Postgres's own estimates, from the last vacuum or analyze.
/// `pg_total_relation_size` would be exact, but it waits for each table's lock: one long
/// `ALTER TABLE` would hang the whole list. A partitioned table counts its partitions, and a
/// TimescaleDB hypertable its chunks, which aren't listed themselves.
pub async fn schema(s: &DataState, slug: &str) -> Result<Vec<SqlTable>> {
    let (_, opts) = project_options(s, slug).await?;
    let _place = s.editor.place(slug)?;
    let (mut conn, _) = connect(&opts).await?;
    let rows: Vec<SchemaRow> = sqlx::query_as(
        "WITH RECURSIVE listed AS (
             SELECT c.oid, c.relkind, c.relname, c.reltuples, n.nspname
               FROM pg_class c
               JOIN pg_namespace n ON n.oid = c.relnamespace
              WHERE c.relkind IN ('r', 'v', 'm', 'f', 'p')
                AND n.nspname NOT IN ('pg_catalog', 'information_schema', 'pg_toast')
                AND n.nspname NOT LIKE '\\_timescaledb%' AND n.nspname NOT LIKE 'timescaledb\\_%'
                AND has_table_privilege(c.oid, 'SELECT')
         ), parts (root, oid) AS (
             SELECT oid, oid FROM listed WHERE relkind IN ('r', 'm', 'p')
             UNION
             SELECT p.root, i.inhrelid
               FROM parts p
               JOIN pg_inherits i ON i.inhparent = p.oid
               JOIN pg_class pc ON pc.oid = i.inhparent
               JOIN pg_class cc ON cc.oid = i.inhrelid
               JOIN pg_namespace cn ON cn.oid = cc.relnamespace
              WHERE pc.relkind = 'p' OR cn.nspname LIKE '\\_timescaledb%'
         ), stored AS (
             SELECT p.root,
                    sum(c.reltuples) FILTER (WHERE c.reltuples >= 0 AND c.relkind <> 'p') AS rows,
                    (sum(c.relpages::bigint
                         + COALESCE(t.relpages, 0)
                         + COALESCE((SELECT sum(x.relpages)
                                       FROM pg_index i JOIN pg_class x ON x.oid = i.indexrelid
                                      WHERE i.indrelid IN (c.oid, c.reltoastrelid)), 0))
                       FILTER (WHERE c.reltuples >= 0 AND c.relkind <> 'p')
                     * current_setting('block_size')::bigint)::bigint AS bytes
               FROM parts p
               JOIN pg_class c ON c.oid = p.oid
               LEFT JOIN pg_class t ON t.oid = c.reltoastrelid AND c.reltoastrelid <> 0
              GROUP BY p.root
         )
         SELECT l.nspname, l.relname,
                CASE l.relkind WHEN 'r' THEN 'table' WHEN 'v' THEN 'view' WHEN 'm' THEN 'materialized view'
                               WHEN 'f' THEN 'foreign table' ELSE 'partitioned table' END,
                COALESCE(st.rows, CASE WHEN l.relkind = 'f' AND l.reltuples >= 0 THEN l.reltuples END)::real,
                st.bytes,
                a.attname, format_type(a.atttypid, a.atttypmod), NOT a.attnotnull,
                EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = l.oid AND i.indisprimary AND a.attnum = ANY (i.indkey))
           FROM listed l
           LEFT JOIN stored st ON st.root = l.oid
           JOIN pg_attribute a ON a.attrelid = l.oid AND a.attnum > 0 AND NOT a.attisdropped
          ORDER BY l.nspname = 'public' DESC, l.nspname, l.relname, a.attnum
          LIMIT 20000",
    )
    .fetch_all(&mut conn)
    .await?;
    let _ = conn.close().await;
    let mut out: Vec<SqlTable> = Vec::new();
    for (schema, name, kind, est, size, col, ty, nullable, pk) in rows {
        if out
            .last()
            .is_none_or(|t| t.schema != schema || t.name != name)
        {
            out.push(SqlTable {
                schema,
                name,
                kind,
                rows_estimate: est.map(|e| e as i64),
                size_bytes: size,
                columns: Vec::new(),
            });
        }
        out.last_mut().unwrap().columns.push(SqlTableColumn {
            name: col,
            type_name: ty,
            nullable,
            primary_key: pk,
        });
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
async fn record(
    s: &DataState,
    project_id: Uuid,
    actor: &str,
    sql: &str,
    mode: &str,
    outcome: &str,
    rows: i64,
    ms: u64,
    error: Option<&str>,
    pending: Option<Uuid>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO data.sql_runs (project_id, actor, sql, mode, outcome, rows, ms, error, pending_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(project_id)
    .bind(actor)
    .bind(sql)
    .bind(mode)
    .bind(outcome)
    .bind(rows)
    .bind(ms.min(i32::MAX as u64) as i32)
    .bind(error.map(|e| e.chars().take(1000).collect::<String>()))
    .bind(pending)
    .execute(&s.db)
    .await?;
    sqlx::query(
        "DELETE FROM data.sql_runs WHERE project_id = $1 AND at < now() - make_interval(days => $2)",
    )
    .bind(project_id)
    .bind(KEEP_DAYS)
    .execute(&s.db)
    .await?;
    Ok(())
}

async fn outcome(s: &DataState, pending: Uuid, outcome: &str) -> Result<()> {
    sqlx::query("UPDATE data.sql_runs SET outcome = $2 WHERE pending_id = $1")
        .bind(pending)
        .bind(outcome)
        .execute(&s.db)
        .await?;
    Ok(())
}

type RunRow = (
    i64,
    String,
    String,
    String,
    String,
    i64,
    i32,
    Option<String>,
    OffsetDateTime,
);

/// The project's latest runs, newest first.
pub async fn history(s: &DataState, slug: &str, limit: i64) -> Result<Vec<SqlRunRecord>> {
    let project_id = floor_core::projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<RunRow> = sqlx::query_as(
        "SELECT id, actor, sql, mode, outcome, rows, ms, error, at FROM data.sql_runs
              WHERE project_id = $1 ORDER BY at DESC, id DESC LIMIT $2",
    )
    .bind(project_id)
    .bind(limit.clamp(1, 200))
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, actor, sql, mode, outcome, rows, ms, error, at)| SqlRunRecord {
                id,
                actor,
                sql,
                mode,
                outcome,
                rows,
                ms,
                error,
                at,
            },
        )
        .collect())
}

type SavedRow = (
    Uuid,
    String,
    String,
    String,
    String,
    OffsetDateTime,
    OffsetDateTime,
);

fn saved(r: SavedRow) -> SavedQuery {
    SavedQuery {
        id: r.0,
        name: r.1,
        sql: r.2,
        created_by: r.3,
        updated_by: r.4,
        created_at: r.5,
        updated_at: r.6,
    }
}

fn check_saved(q: &PutSavedQuery) -> Result<()> {
    let n = q.name.trim().chars().count();
    if n == 0 || n > 100 {
        return Err(Error::invalid("name a query in 1-100 characters"));
    }
    if q.sql.len() > MAX_SQL {
        return Err(Error::invalid("a query can be at most 100,000 characters"));
    }
    Ok(())
}

fn name_taken(e: sqlx::Error) -> Error {
    match e.as_database_error().and_then(|d| d.code()) {
        Some(c) if c == "23505" => Error::conflict("there's already a saved query with that name"),
        _ => e.into(),
    }
}

pub async fn list_saved(s: &DataState, slug: &str) -> Result<Vec<SavedQuery>> {
    let project_id = floor_core::projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<SavedRow> = sqlx::query_as(
        "SELECT id, name, sql, created_by, updated_by, created_at, updated_at FROM data.saved_queries
          WHERE project_id = $1 ORDER BY lower(name)",
    )
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(saved).collect())
}

pub async fn create_saved(
    s: &DataState,
    slug: &str,
    actor: &str,
    q: PutSavedQuery,
) -> Result<SavedQuery> {
    check_saved(&q)?;
    let project_id = floor_core::projects::id_for_slug(&s.db, slug).await?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM data.saved_queries WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(&s.db)
            .await?;
    if count >= 500 {
        return Err(Error::invalid(
            "a project can keep 500 saved queries: delete some first",
        ));
    }
    let row: SavedRow = sqlx::query_as(
        "INSERT INTO data.saved_queries (id, project_id, name, sql, created_by, updated_by)
         VALUES ($1, $2, $3, $4, $5, $5)
         RETURNING id, name, sql, created_by, updated_by, created_at, updated_at",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(q.name.trim())
    .bind(&q.sql)
    .bind(actor)
    .fetch_one(&s.db)
    .await
    .map_err(name_taken)?;
    Ok(saved(row))
}

pub async fn update_saved(
    s: &DataState,
    slug: &str,
    actor: &str,
    id: Uuid,
    q: PutSavedQuery,
) -> Result<SavedQuery> {
    check_saved(&q)?;
    let project_id = floor_core::projects::id_for_slug(&s.db, slug).await?;
    let row: Option<SavedRow> = sqlx::query_as(
        "UPDATE data.saved_queries SET name = $3, sql = $4, updated_by = $5, updated_at = now()
          WHERE id = $1 AND project_id = $2
         RETURNING id, name, sql, created_by, updated_by, created_at, updated_at",
    )
    .bind(id)
    .bind(project_id)
    .bind(q.name.trim())
    .bind(&q.sql)
    .bind(actor)
    .fetch_optional(&s.db)
    .await
    .map_err(name_taken)?;
    row.map(saved)
        .ok_or_else(|| Error::not_found("saved query not found"))
}

pub async fn delete_saved(s: &DataState, slug: &str, id: Uuid) -> Result<()> {
    let project_id = floor_core::projects::id_for_slug(&s.db, slug).await?;
    let done = sqlx::query("DELETE FROM data.saved_queries WHERE id = $1 AND project_id = $2")
        .bind(id)
        .bind(project_id)
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("saved query not found"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_words() {
        assert_eq!(first_word("select 1"), "select");
        assert_eq!(
            first_word("  -- hi\n /* a /* nested */ c */ ((SELECT 1))"),
            "select"
        );
        assert_eq!(first_word("\nCOMMIT"), "commit");
        assert_eq!(first_word("-- only a comment"), "");
    }

    #[test]
    fn refuses_transaction_control() {
        for sql in [
            "commit",
            "  begin;",
            "SET statement_timeout = 0",
            "/* x */ rollback",
            "copy t from stdin",
        ] {
            assert!(check(sql).is_err(), "{sql}");
        }
        for sql in [
            "select 1",
            "update t set a = 1",
            "with x as (select 1) select * from x",
            "create table t (a int)",
        ] {
            assert!(check(sql).is_ok(), "{sql}");
        }
        assert!(check("   ").is_err());
    }
}
