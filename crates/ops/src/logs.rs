//! The console's log explorer, read straight from the system journal with `journalctl` (see
//! `journal`). journald keeps the lines (`SystemMaxUse`, `MaxRetentionSec` in install.sh); floord
//! keeps none of its own.
//!
//! A query is words and `field:value` terms, all of which must match:
//! - `timeout` or `"no route"`: the message contains it (any case);
//! - `level:warn`, `source:postgres`, `project:sl`, `unit:mediamtx.service`, or any field of the
//!   line: equal to it (any case); `value*` matches the start, `field:*` that the field is there;
//! - `-term`: the term must not match.

use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;

use floor::api::{LogHits, LogLine};
use floor_core::{Error, Result};
use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use uuid::Uuid;

use crate::OpsState;

/// Events from workers use this target, with `project` and `worker` fields.
pub const WORKER_TARGET: &str = "floor_worker";

/// The most entries one request reads, so a search over days stays quick.
const SCAN_LIMIT: usize = 200_000;

#[derive(Debug, Default, Deserialize)]
pub struct LogQuery {
    /// Words and `field:value` terms, e.g. `timeout source:floord.webhooks`; empty matches all.
    pub query: Option<String>,
    /// Only this project's lines: floord's lines about it, and its apps' containers.
    pub project: Option<String>,
    /// Comma-separated levels to keep, e.g. `warn,error`.
    pub levels: Option<String>,
    /// Comma-separated sources to keep.
    pub sources: Option<String>,
    /// Look back this many minutes (default 60, at most 14 days).
    pub minutes: Option<i64>,
    /// Lines to return (default 200, at most 2000).
    pub limit: Option<u32>,
}

/// `WARNING`, `warn`, `W` → `warn`.
pub fn normalize_level(l: &str) -> String {
    match l.trim().to_ascii_lowercase().as_str() {
        "error" | "err" | "fatal" | "critical" | "crit" | "emergency" | "alert" | "e" => "error",
        "warn" | "warning" | "w" => "warn",
        "info" | "notice" | "i" => "info",
        "debug" | "trace" | "d" => "debug",
        _ => "",
    }
    .to_owned()
}

/// Drop terminal colour codes (`ESC[32m`) some services write into their lines.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            // Parameters, then one final letter.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn list(csv: Option<&str>) -> Vec<String> {
    csv.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    Text(String),
    Field(String, String),
}

#[derive(Debug, Clone, PartialEq)]
struct Filter {
    terms: Vec<(bool, Term)>,
}

/// Split on spaces, keeping "quoted phrases" (and `field:"quoted"`) whole.
fn words(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in q.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_filter(q: &str) -> Result<Filter> {
    let mut terms = Vec::new();
    for w in words(q) {
        if w == "AND" || w == "*" {
            continue;
        }
        if w == "OR" || w == "NOT" {
            return Err(Error::invalid(
                "OR and NOT aren't supported: every term must match; put - before one to exclude it",
            ));
        }
        let (neg, w) = match w.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest.to_owned()),
            _ => (false, w),
        };
        let term = match w.split_once(':') {
            Some((f, v))
                if !f.is_empty()
                    && f.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') =>
            {
                Term::Field(f.to_ascii_lowercase(), v.to_lowercase())
            }
            _ => Term::Text(w.to_lowercase()),
        };
        terms.push((neg, term));
    }
    Ok(Filter { terms })
}

fn value_matches(have: &str, want: &str) -> bool {
    if want == "*" {
        return true;
    }
    let have = have.to_lowercase();
    match want.strip_suffix('*') {
        Some(prefix) => have.starts_with(prefix),
        None => have == want,
    }
}

impl Filter {
    fn matches(&self, l: &LogLine) -> bool {
        self.terms.iter().all(|(neg, t)| {
            let hit = match t {
                Term::Text(s) => l.message.to_lowercase().contains(s.as_str()),
                Term::Field(f, v) => match f.as_str() {
                    "level" => value_matches(&l.level, v),
                    "source" => value_matches(&l.source, v),
                    "message" | "msg" => l.message.to_lowercase().contains(v.as_str()),
                    f => l.fields.get(f).is_some_and(|have| value_matches(have, v)),
                },
            };
            hit != *neg
        })
    }

    /// A word every matching entry's raw message has, for `journalctl --grep`.
    fn grep(&self) -> Option<String> {
        self.terms
            .iter()
            .filter_map(|(neg, t)| match (neg, t) {
                (false, Term::Text(s)) => Some(s.clone()),
                _ => None,
            })
            .max_by_key(String::len)
    }
}

/// A project's lines: floord's about it, and its apps' containers
/// (`floor-app-<project>-<target>-<environment>-<id>`).
/// One project's lines: what floord says about it, and what its own apps print. Only floord's
/// `project` field counts: an app can print any JSON it likes, another project's name included.
struct ProjectScope {
    slug: String,
    /// The systemd units of its deployments, and the name of the app each ran.
    units: HashMap<String, String>,
}

const FLOORD_UNIT: &str = "floord.service";

impl ProjectScope {
    fn matches(&self, l: &LogLine) -> bool {
        // Always the unit journald saw: `line_of` writes it over a field of the line's own.
        match l.fields.get("unit").map(String::as_str) {
            Some(FLOORD_UNIT) => l.fields.get("project") == Some(&self.slug),
            Some(unit) => self.units.contains_key(unit),
            None => false,
        }
    }

    /// Its apps' lines go by the app's name, not by the deployment's id.
    fn name(&self, l: &mut LogLine) {
        if let Some(app) = l.fields.get("unit").and_then(|u| self.units.get(u)) {
            l.source.clone_from(app);
        }
    }
}

async fn project_scope(s: &OpsState, q: &LogQuery) -> Result<Option<ProjectScope>> {
    let Some(slug) = q
        .project
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    else {
        return Ok(None);
    };
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1")
        .bind(slug)
        .fetch_optional(&s.db)
        .await?;
    let id = id.ok_or_else(|| Error::not_found(format!("no project {slug}")))?;
    let deployments: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT d.id, t.name FROM deploys.deployments d JOIN deploys.targets t ON t.id = d.target_id
          WHERE t.project_id = $1 AND t.kind = 'app'",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    Ok(Some(ProjectScope {
        slug: slug.to_owned(),
        units: deployments
            .into_iter()
            .flat_map(|(id, app)| {
                // Until December 2026 units were named by the whole id; their lines are still here.
                [floor_core::unit_instance(id), id.simple().to_string()].map(|i| {
                    [
                        (format!("floor-app@{i}.service"), app.clone()),
                        (format!("floor-migrate@{i}.service"), app.clone()),
                    ]
                })
            })
            .flatten()
            .collect(),
    }))
}

fn window(q: &LogQuery) -> (OffsetDateTime, OffsetDateTime) {
    let minutes = q.minutes.unwrap_or(60).clamp(1, 14 * 24 * 60);
    let end = OffsetDateTime::now_utc();
    (end - time::Duration::minutes(minutes), end)
}

/// What a request keeps: its terms, project, levels and sources.
struct Keep {
    filter: Filter,
    project: Option<ProjectScope>,
    levels: Vec<String>,
    sources: Vec<String>,
}

impl Keep {
    /// Whether the line is the project's (when there is one) and matches the terms.
    fn terms(&self, l: &mut LogLine) -> bool {
        if let Some(p) = &self.project {
            if !p.matches(l) {
                return false;
            }
            p.name(l);
        }
        self.filter.matches(l)
    }
    fn level(&self, l: &LogLine) -> bool {
        self.levels.is_empty() || self.levels.contains(&l.level)
    }
    fn source(&self, l: &LogLine) -> bool {
        self.sources.is_empty() || self.sources.contains(&l.source)
    }
}

async fn keep(s: &OpsState, q: &LogQuery) -> Result<Keep> {
    Ok(Keep {
        filter: parse_filter(q.query.as_deref().unwrap_or_default())?,
        project: project_scope(s, q).await?,
        levels: list(q.levels.as_deref()),
        sources: list(q.sources.as_deref()),
    })
}

/// Read the journal over `(start, end]`, newest first when `reverse`, until `each` says stop.
async fn scan(
    start: OffsetDateTime,
    end: OffsetDateTime,
    reverse: bool,
    grep: Option<&str>,
    mut each: impl FnMut(LogLine) -> bool,
) -> Result<()> {
    let mut cmd = Command::new("journalctl");
    cmd.args(["--output=json", "--all", "--quiet", "--no-pager"])
        // Only what `journal::line_of` reads: a third of each entry, so far less to parse.
        .arg(
            "--output-fields=MESSAGE,PRIORITY,_SYSTEMD_UNIT,SYSLOG_IDENTIFIER,CONTAINER_NAME,_COMM",
        )
        .arg(format!("--since=@{}", start.unix_timestamp()))
        .arg(format!("--until=@{}", end.unix_timestamp()));
    if reverse {
        cmd.arg("--reverse");
    }
    if let Some(g) = grep {
        cmd.arg(format!("--grep={}", regex::escape(g)))
            .arg("--case-sensitive=false");
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            Error::Upstream(if e.kind() == std::io::ErrorKind::NotFound {
                "there's no system journal here: logs come from journalctl on a Floor server".into()
            } else {
                format!("journalctl: {e}")
            })
        })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Upstream("journalctl gave no output".into()))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut read = 0usize;
    let mut stopped = false;
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| Error::Upstream(format!("journalctl: {e}")))?
    {
        read += 1;
        if let Ok(Value::Object(entry)) = serde_json::from_str::<Value>(&line)
            && let Some(l) = crate::journal::line_of(&entry)
            && !each(l)
        {
            stopped = true;
            break;
        }
        if read >= SCAN_LIMIT {
            stopped = true;
            break;
        }
    }
    if stopped {
        let _ = child.kill().await;
        return Ok(());
    }
    let out = child
        .wait_with_output()
        .await
        .map_err(|e| Error::Upstream(format!("journalctl: {e}")))?;
    if !out.status.success() && read == 0 {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        // journalctl built without pattern matching: search without the prefilter.
        if grep.is_some() && msg.to_ascii_lowercase().contains("pattern") {
            return Box::pin(scan(start, end, reverse, None, each)).await;
        }
        if !msg.is_empty() {
            return Err(Error::Upstream(format!("journalctl: {msg}")));
        }
    }
    Ok(())
}

pub async fn query(s: &OpsState, q: &LogQuery) -> Result<Vec<LogLine>> {
    let (start, end) = window(q);
    let limit = q.limit.unwrap_or(200).clamp(1, 2000) as usize;
    let keep = keep(s, q).await?;
    let mut out = Vec::new();
    scan(start, end, true, keep.filter.grep().as_deref(), |mut l| {
        if keep.terms(&mut l) && keep.level(&l) && keep.source(&l) {
            out.push(l);
        }
        out.len() < limit
    })
    .await?;
    Ok(out)
}

/// Counts over time by level, and per source and level (each ignoring its own filter, so the
/// filter lists show what unticking would bring back).
pub async fn hits(s: &OpsState, q: &LogQuery) -> Result<LogHits> {
    let (start, end) = window(q);
    let span = (end - start).whole_seconds().max(60) as u64;
    // About 30 bars, on a whole-minute step.
    let step = (span / 30).max(60).div_ceil(60) * 60;
    let first = start.unix_timestamp() - start.unix_timestamp() % step as i64;
    let n = ((end.unix_timestamp() - first) as u64 / step + 1) as usize;
    let buckets: Vec<i64> = (0..n).map(|i| first + (i as u64 * step) as i64).collect();
    let keep = keep(s, q).await?;
    let mut levels: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut sources: BTreeMap<String, u64> = BTreeMap::new();
    let mut level_counts: BTreeMap<String, u64> = BTreeMap::new();
    let mut total = 0;
    scan(start, end, false, keep.filter.grep().as_deref(), |mut l| {
        if !keep.terms(&mut l) {
            return true;
        }
        let (lv, src) = (keep.level(&l), keep.source(&l));
        if lv {
            *sources.entry(l.source.clone()).or_insert(0) += 1;
        }
        if src {
            *level_counts.entry(l.level.clone()).or_insert(0) += 1;
        }
        if lv && src {
            let i = ((l.time.unix_timestamp() - first).max(0) as u64 / step) as usize;
            let row = levels.entry(l.level).or_insert_with(|| vec![0; n]);
            row[i.min(n - 1)] += 1;
            total += 1;
        }
        true
    })
    .await?;
    Ok(LogHits {
        total,
        step_secs: step,
        buckets,
        levels,
        sources,
        level_counts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(level: &str, source: &str, msg: &str, fields: &[(&str, &str)]) -> LogLine {
        LogLine {
            time: OffsetDateTime::UNIX_EPOCH,
            level: level.into(),
            source: source.into(),
            message: msg.into(),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn terms_match() {
        let l = line(
            "warn",
            "floord.webhooks",
            "Delivery timed out after 10 s",
            &[("project", "sl"), ("attempt", "3")],
        );
        let m = |q: &str| parse_filter(q).unwrap().matches(&l);
        assert!(m(""));
        assert!(m("timed"));
        assert!(m("\"timed out\" project:sl"));
        assert!(m("source:floord.* AND level:WARN"));
        assert!(m("attempt:* -error"));
        assert!(!m("project:sac"));
        assert!(!m("-timed"));
        assert!(!m("missing:*"));
        assert!(parse_filter("a OR b").is_err());
        assert_eq!(
            parse_filter("project:sl \"time out\" x")
                .unwrap()
                .grep()
                .as_deref(),
            Some("time out")
        );
    }

    #[test]
    fn projects_see_their_own_apps_and_what_floord_says_of_them() {
        let mine = "floor-app@01a1d3a65e63731a80ee52a07efaef84.service";
        let theirs = "floor-app@01a1d3a65e63731a80ee52a07efaef85.service";
        let scope = ProjectScope {
            slug: "sl".into(),
            units: HashMap::from([(mine.to_owned(), "api".to_owned())]),
        };
        let from = |unit: &str, project: &str| {
            line("info", "x", "x", &[("unit", unit), ("project", project)])
        };
        assert!(scope.matches(&from("floord.service", "sl")));
        assert!(!scope.matches(&from("floord.service", "sac")));
        // An app's lines are its project's, whatever project they claim to be about.
        assert!(scope.matches(&from(mine, "sac")));
        assert!(!scope.matches(&from(theirs, "sl")));
        assert!(!scope.matches(&line("info", "x", "x", &[("project", "sl")])));

        let mut l = from(mine, "sl");
        scope.name(&mut l);
        assert_eq!(l.source, "api");
    }

    #[test]
    fn colour_codes_go() {
        assert_eq!(
            strip_ansi("\u{1b}[2m2026\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m ok"),
            "2026  INFO ok"
        );
    }
}
