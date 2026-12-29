//! Backups of the Postgres server with pgBackRest: Postgres archives every WAL segment to the
//! repository (`archive_command`, at least once a minute), and floord takes a full backup each
//! week and a differential one each day, which together allow a restore to any point since the
//! oldest kept backup (7-14 days).
//!
//! pgBackRest is installed in the Postgres image and must run where the data directory is, so
//! floord runs it through Postgres itself (`COPY … FROM PROGRAM`). That needs the superuser
//! login Floor already uses for project databases; no Docker socket or sidecar is involved.
//! Only fixed command lines built here are run.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use floor::api::{Archiving, Backup, BackupRun, BackupStatus, ReportDrill, RestoreDrill};
use floor_core::{Error, Result};
use serde_json::Value;
use sqlx::{Connection as _, PgConnection};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DataState;
use crate::sql::{exec, literal};

/// Daily at 02:15 Pakistan time; full on Sundays (or when the last full is a week old).
const SCHEDULE: &str = "15 2 * * *";
const ZONE: &str = "Asia/Karachi";
const FULL_EVERY: Duration = Duration::from_secs(6 * 24 * 3600 + 12 * 3600);
const CHECK_EVERY: Duration = Duration::from_secs(600);

pub struct Backups {
    repository: String,
    state: Mutex<RunState>,
}

#[derive(Default)]
struct RunState {
    running: Option<BackupRun>,
    last: Option<BackupRun>,
    stanza_ready: bool,
    /// Whether the repository is off this server ([`off_server`]).
    off_server: Option<bool>,
    /// Backups that failed in a row, and when the last one ended: the scheduler waits longer
    /// after each (30 minutes, doubling, at most 6 hours) instead of retrying every check.
    failures: u32,
    failed_at: Option<OffsetDateTime>,
}

/// How long the scheduler waits after `failures` failed backups in a row.
fn backoff(failures: u32) -> Duration {
    let mins = 30u64.saturating_mul(1 << failures.saturating_sub(1).min(4));
    Duration::from_secs(mins.min(360) * 60)
}

impl Backups {
    pub fn new(repository: &str) -> Arc<Self> {
        Arc::new(Self {
            repository: repository.to_owned(),
            state: Mutex::default(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Full,
    Diff,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "full" => Ok(Self::Full),
            "diff" => Ok(Self::Diff),
            _ => Err(Error::invalid("kind must be full or diff")),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Diff => "diff",
        }
    }
}

fn backups(s: &DataState) -> Result<&Arc<Backups>> {
    s.backups
        .as_ref()
        .ok_or_else(|| Error::conflict("backups are off: floord has no data.backups settings"))
}

/// Run `pgbackrest <args>` in the Postgres server's container; returns (exit code, output).
async fn pgbackrest(s: &DataState, args: &'static str) -> Result<(i32, String)> {
    let mut conn = PgConnection::connect_with(&s.postgres_options).await?;
    exec(&mut conn, "SET statement_timeout = 0".into()).await?;
    exec(
        &mut conn,
        "CREATE TEMP TABLE pgbackrest_out (n serial, line text)".into(),
    )
    .await?;
    // Always exit 0 so the output survives a failure; the real exit code is the last line,
    // after a newline of its own (`info --output=json` doesn't end with one).
    let program = format!("pgbackrest {args} 2>&1; code=$?; echo; echo \"__exit=$code\"");
    let copied = exec(
        &mut conn,
        format!(
            "COPY pgbackrest_out (line) FROM PROGRAM {} WITH (FORMAT csv, DELIMITER E'\\x01', QUOTE E'\\x02')",
            literal(&program)
        ),
    )
    .await;
    if let Err(e) = copied {
        let msg = format!("{e}");
        return Err(
            if msg.contains("permission denied") || msg.contains("must be superuser") {
                Error::conflict(
                    "floord's Postgres login can't run pgBackRest: it needs superuser (or pg_execute_server_program)",
                )
            } else {
                e
            },
        );
    }
    let lines: Vec<Option<String>> =
        sqlx::query_scalar("SELECT line FROM pgbackrest_out ORDER BY n")
            .fetch_all(&mut conn)
            .await?;
    conn.close().await?;
    let mut lines: Vec<String> = lines.into_iter().map(Option::unwrap_or_default).collect();
    let code = lines
        .pop()
        .and_then(|l| {
            l.strip_prefix("__exit=")
                .and_then(|c| c.trim().parse().ok())
        })
        .unwrap_or(-1);
    Ok((code, lines.join("\n")))
}

/// Whether the repository is off this server, from the options pgBackRest logs as a command
/// begins: `--repo1-type=s3` and the like. On this machine's own disk it names no type (or
/// `posix`), and `None` is output without that line.
fn off_server(output: &str) -> Option<bool> {
    let begun = output.lines().find(|l| l.contains("command begin"))?;
    let mut options = begun.split_whitespace();
    Some(options.any(|o| {
        o.strip_prefix("--repo")
            .and_then(|o| o.split_once("-type="))
            .is_some_and(|(n, kind)| {
                n.bytes().all(|b| b.is_ascii_digit()) && !matches!(kind, "posix" | "cifs")
            })
            || o.starts_with("--repo1-host=")
    }))
}

/// The most useful line of a failed run: its ERROR line, else its last line.
fn failure(output: &str) -> String {
    output
        .lines()
        .find(|l| l.contains("ERROR"))
        .or_else(|| output.lines().last())
        .map(|l| {
            l.split_once("ERROR: ")
                .map_or(l, |(_, m)| m)
                .trim()
                .to_owned()
        })
        .unwrap_or_else(|| "pgbackrest failed without output".into())
}

async fn info(s: &DataState) -> Result<Value> {
    let (code, out) = pgbackrest(s, "--output=json info").await?;
    if code != 0 {
        return Err(Error::Internal(anyhow::anyhow!(
            "pgbackrest info: {}",
            failure(&out)
        )));
    }
    let all: Value = serde_json::from_str(out.trim())
        .map_err(|e| Error::Internal(anyhow::anyhow!("unreadable pgbackrest info: {e}")))?;
    Ok(all
        .as_array()
        .and_then(|a| {
            a.iter()
                .find(|st| st["name"] == "floor")
                .or_else(|| a.first())
        })
        .cloned()
        .unwrap_or(Value::Null))
}

fn ts(v: &Value) -> Option<OffsetDateTime> {
    v.as_i64()
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
}

fn parse_backups(stanza: &Value) -> Vec<Backup> {
    let mut list: Vec<Backup> = stanza["backup"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|b| b["error"] != true)
                .filter_map(|b| {
                    Some(Backup {
                        label: b["label"].as_str()?.to_owned(),
                        kind: b["type"].as_str().unwrap_or("full").to_owned(),
                        started_at: ts(&b["timestamp"]["start"])?,
                        finished_at: ts(&b["timestamp"]["stop"])?,
                        database_bytes: b["info"]["size"].as_i64().unwrap_or(0),
                        stored_bytes: b["info"]["repository"]["delta"].as_i64().unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by_key(|b| std::cmp::Reverse(b.started_at));
    list
}

#[derive(sqlx::FromRow)]
struct ArchiverRow {
    archive_mode: String,
    last_archived_wal: Option<String>,
    last_archived_time: Option<OffsetDateTime>,
    failed_count: i64,
    last_failed_wal: Option<String>,
    last_failed_time: Option<OffsetDateTime>,
}

async fn archiving(s: &DataState) -> Result<Archiving> {
    let r: ArchiverRow = sqlx::query_as(
        "SELECT current_setting('archive_mode') AS archive_mode, last_archived_wal,
                last_archived_time, failed_count, last_failed_wal, last_failed_time
         FROM pg_stat_archiver",
    )
    .fetch_one(&s.postgres)
    .await?;
    Ok(Archiving {
        enabled: r.archive_mode != "off",
        last_archived_wal: r.last_archived_wal,
        last_archived_at: r.last_archived_time,
        failed_count: r.failed_count,
        last_failed_wal: r.last_failed_wal,
        last_failed_at: r.last_failed_time,
    })
}

/// When the next scheduled backup is due, given the newest one.
fn next_due(newest: Option<&Backup>) -> Result<OffsetDateTime> {
    let Some(b) = newest else {
        return Ok(OffsetDateTime::now_utc());
    };
    let cron = floor_jobs::cron::parse(SCHEDULE)?;
    let zone = jiff::tz::TimeZone::get(ZONE).map_err(|e| Error::Internal(e.into()))?;
    floor_jobs::cron::next_after(&cron, &zone, b.finished_at)
}

#[derive(sqlx::FromRow)]
struct DrillRow {
    at: OffsetDateTime,
    ok: bool,
    duration_secs: i64,
    backup_label: Option<String>,
    target: String,
    notes: Option<String>,
    recorded_by: String,
}

async fn drills(s: &DataState) -> Result<Vec<RestoreDrill>> {
    let rows: Vec<DrillRow> = sqlx::query_as(
        "SELECT at, ok, duration_secs, backup_label, target, notes, recorded_by
         FROM data.restore_drills ORDER BY at DESC LIMIT 5",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| RestoreDrill {
            at: r.at,
            ok: r.ok,
            duration_secs: r.duration_secs,
            backup_label: r.backup_label,
            target: r.target,
            notes: r.notes,
            recorded_by: r.recorded_by,
        })
        .collect())
}

pub async fn status(s: &DataState) -> Result<BackupStatus> {
    let drills = drills(s).await?;
    let files = crate::files_backup::status(s).await?;
    let Some(b) = s.backups.as_ref() else {
        return Ok(BackupStatus {
            configured: false,
            repository: String::new(),
            off_server: None,
            ok: false,
            error: None,
            backups: vec![],
            restore_from: None,
            archiving: None,
            running: None,
            last_run: None,
            next_run_at: None,
            drills,
            files,
        });
    };
    let (running, last_run, off_server) = {
        let st = b.state.lock().expect("backup state lock");
        (st.running.clone(), st.last.clone(), st.off_server)
    };
    let archiving = archiving(s).await.ok();
    let (ok, error, backups) = match info(s).await {
        Ok(stanza) => {
            let code = stanza["status"]["code"].as_i64().unwrap_or(99);
            let msg = stanza["status"]["message"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let list = parse_backups(&stanza);
            match code {
                0 => (true, None, list),
                2 => (true, Some("no backups yet".to_owned()), list),
                _ => (false, Some(msg), list),
            }
        }
        Err(e) => (false, Some(e.to_string()), vec![]),
    };
    let error = match (&archiving, error) {
        (Some(a), _) if !a.enabled => Some(
            "WAL archiving is off: start Postgres with archive_mode=on and the pgBackRest archive_command"
                .to_owned(),
        ),
        (_, e) => e,
    };
    Ok(BackupStatus {
        configured: true,
        repository: b.repository.clone(),
        off_server,
        ok: ok && archiving.as_ref().is_some_and(|a| a.enabled),
        error,
        restore_from: backups.last().map(|b| b.started_at),
        next_run_at: next_due(backups.first()).ok(),
        backups,
        archiving,
        running,
        last_run,
        drills,
        files,
    })
}

/// Create the repository's stanza if needed (safe to repeat).
async fn ensure_stanza(s: &DataState, b: &Backups) -> Result<()> {
    if b.state.lock().expect("backup state lock").stanza_ready {
        return Ok(());
    }
    let (code, out) = pgbackrest(s, "--log-level-console=info stanza-create").await?;
    if let Some(off) = off_server(&out) {
        b.state.lock().expect("backup state lock").off_server = Some(off);
    }
    if code != 0 {
        return Err(Error::Internal(anyhow::anyhow!(
            "pgbackrest stanza-create: {}",
            failure(&out)
        )));
    }
    b.state.lock().expect("backup state lock").stanza_ready = true;
    Ok(())
}

/// Take a backup now (in the background); errors if one is already running.
pub fn start(s: &DataState, kind: Kind, actor: &str) -> Result<BackupRun> {
    let b = backups(s)?.clone();
    let run = BackupRun {
        kind: kind.as_str().to_owned(),
        started_at: OffsetDateTime::now_utc(),
        finished_at: None,
        ok: None,
        message: None,
    };
    {
        let mut st = b.state.lock().expect("backup state lock");
        if let Some(r) = &st.running {
            return Err(Error::conflict(format!(
                "a {} backup has been running since {}",
                r.kind, r.started_at
            )));
        }
        st.running = Some(run.clone());
    }
    tracing::info!(kind = kind.as_str(), %actor, "backup started");
    let s = s.clone();
    tokio::spawn(async move { run_backup(&s, &b, kind).await });
    Ok(run)
}

async fn run_backup(s: &DataState, b: &Backups, kind: Kind) {
    let note = std::sync::Mutex::new(None::<(bool, String)>);
    floor_jobs::platform::run(&s.db, "backup", "daily 02:15", async {
        ensure_stanza(s, b).await?;
        let args = match kind {
            Kind::Full => "backup --type=full",
            Kind::Diff => "backup --type=diff",
        };
        let (code, out) = pgbackrest(s, args).await?;
        if code != 0 {
            let why = failure(&out);
            *note.lock().expect("note lock") = Some((false, why.clone()));
            return Err(Error::Internal(anyhow::anyhow!(
                "{} backup failed: {why}",
                kind.as_str()
            )));
        }
        let newest = info(s)
            .await
            .ok()
            .map(|st| parse_backups(&st))
            .and_then(|l| l.into_iter().next());
        let msg = match newest {
            Some(n) => format!(
                "{} backup {}: {} MB of data, {} MB stored",
                n.kind,
                n.label,
                n.database_bytes / 1_000_000,
                n.stored_bytes / 1_000_000
            ),
            None => format!("{} backup done", kind.as_str()),
        };
        *note.lock().expect("note lock") = Some((true, msg.clone()));
        Ok(Some(msg))
    })
    .await;
    let (ok, message) = note
        .into_inner()
        .expect("note lock")
        .unwrap_or((false, "backup didn't start; see floord's log".into()));
    let mut st = b.state.lock().expect("backup state lock");
    if ok {
        st.failures = 0;
        st.failed_at = None;
    } else {
        st.failures += 1;
        st.failed_at = Some(OffsetDateTime::now_utc());
    }
    let run = st.running.take().map(|r| BackupRun {
        finished_at: Some(OffsetDateTime::now_utc()),
        ok: Some(ok),
        message: Some(message),
        ..r
    });
    st.last = run;
}

/// Take the scheduled backup when it is due.
pub fn spawn_scheduler(s: DataState) {
    let Some(b) = s.backups.clone() else {
        return;
    };
    tokio::spawn(async move {
        // Let floord finish starting before the first check.
        tokio::time::sleep(Duration::from_secs(30)).await;
        let mut tick = tokio::time::interval(CHECK_EVERY);
        loop {
            tick.tick().await;
            if let Err(e) = ensure_stanza(&s, &b).await {
                tracing::warn!(error = %e, "backups aren't ready");
                continue;
            }
            let list = match info(&s).await {
                Ok(st) => parse_backups(&st),
                Err(e) => {
                    tracing::warn!(error = %e, "reading backup status failed");
                    continue;
                }
            };
            let mut due = next_due(list.first()).unwrap_or_else(|_| OffsetDateTime::now_utc());
            {
                let st = b.state.lock().expect("backup state lock");
                if let Some(at) = st.failed_at {
                    due = due.max(at + backoff(st.failures));
                }
            }
            if OffsetDateTime::now_utc() < due {
                continue;
            }
            let last_full = list.iter().find(|b| b.kind == "full");
            let kind = match last_full {
                Some(f) if OffsetDateTime::now_utc() - f.finished_at < FULL_EVERY => Kind::Diff,
                _ => Kind::Full,
            };
            match start(&s, kind, "schedule") {
                Ok(_) | Err(Error::Conflict(_)) => {}
                Err(e) => tracing::warn!(error = %e, "starting the scheduled backup failed"),
            }
        }
    });
}

pub async fn record_drill(s: &DataState, input: ReportDrill, actor: &str) -> Result<RestoreDrill> {
    if input.duration_secs < 0 {
        return Err(Error::invalid("duration_secs can't be negative"));
    }
    let target = input.target.unwrap_or_else(|| "latest".into());
    let notes = input
        .notes
        .map(|n| n.chars().take(2000).collect::<String>());
    sqlx::query(
        "INSERT INTO data.restore_drills
            (id, ok, duration_secs, backup_label, target, notes, recorded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(input.ok)
    .bind(input.duration_secs)
    .bind(input.backup_label.as_deref().filter(|l| !l.is_empty()))
    .bind(target.chars().take(100).collect::<String>())
    .bind(notes.as_deref())
    .bind(actor)
    .execute(&s.db)
    .await?;
    tracing::info!(ok = input.ok, %actor, "restore drill recorded");
    drills(s)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Internal(anyhow::anyhow!("drill not saved")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pgbackrest_info() {
        let stanza: Value = serde_json::json!({
            "name": "floor", "status": { "code": 0, "message": "ok" },
            "backup": [
                { "label": "20261112-074226F", "type": "full", "error": false,
                  "timestamp": { "start": 1794469346, "stop": 1794469361 },
                  "info": { "size": 59951310, "repository": { "delta": 6789216, "size": 6789216 } } },
                { "label": "20261113-021500F_20261113-021500D", "type": "diff", "error": false,
                  "timestamp": { "start": 1794518100, "stop": 1794518110 },
                  "info": { "size": 60000000, "repository": { "delta": 120000 } } }
            ]
        });
        let list = parse_backups(&stanza);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, "diff");
        assert_eq!(list[1].stored_bytes, 6_789_216);
        // The next run after a backup at 07:42 UTC (12:42 PKT) is 02:15 PKT the next day.
        let next = next_due(list.last()).unwrap();
        assert_eq!(
            next.unix_timestamp() - list[1].finished_at.unix_timestamp(),
            13 * 3600 + 33 * 60 - 41
        );
        let begun = |options: &str| {
            off_server(&format!(
                "2026-12-25 11:40:01.120 P00   INFO: stanza-create command begin 2.50: \
                 --exec-id=1-a --pg1-path=/x {options} --stanza=floor\nP00 INFO: done"
            ))
        };
        assert_eq!(begun("--repo1-path=/var/lib/pgbackrest"), Some(false));
        assert_eq!(begun("--repo1-type=posix"), Some(false));
        assert_eq!(
            begun("--repo1-cipher-type=aes-256-cbc --repo1-retention-full-type=count"),
            Some(false)
        );
        assert_eq!(begun("--repo1-path=/p --repo1-type=s3"), Some(true));
        assert_eq!(off_server("P00 ERROR: [037]: no stanza"), None);
        assert_eq!(
            failure("INFO: x\nP00 ERROR: [056]: no primary\nend"),
            "[056]: no primary"
        );
    }
}
