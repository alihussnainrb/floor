//! `floor logs`: what a project's apps print, and what Floor says about the project.

use std::collections::HashSet;
use std::io::IsTerminal;
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, ValueEnum};
use floor::api::LogLine;
use humantime_serde::re::humantime;
use time::OffsetDateTime;
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;

use crate::client::Client;
use crate::print_json;

/// How long the journal keeps lines, and the furthest back a request may look.
const KEPT: Duration = Duration::from_secs(14 * 24 * 3600);
/// Lines in one answer at most.
const MOST: u32 = 2000;

#[derive(Debug, Args)]
#[command(after_help = "\
Search terms must all match:
  floor logs gates 'timed out'               the text of a line
  floor logs gates route:/api/gates/{id}     a field: also source, request_id, trigger
  floor logs gates 'trigger:mqtt*' --not ok  the start of a field, without the lines that say ok")]
pub struct LogsArgs {
    /// The project (default: floor.toml's, in this folder).
    project: Option<String>,
    /// Words and field:value terms.
    search: Vec<String>,
    /// Leave out the lines this term matches; repeat for several.
    #[arg(long, value_name = "TERM")]
    not: Vec<String>,
    /// How far back, e.g. 15m, 6h, 2d.
    #[arg(long, default_value = "1h", value_parser = humantime::parse_duration)]
    since: Duration,
    /// Only these levels; repeat for several.
    #[arg(long, value_enum)]
    level: Vec<Level>,
    /// Only these apps' lines, or floord's (`floord.jobs`); repeat for several.
    #[arg(long)]
    source: Vec<String>,
    /// Lines to print, the newest ones.
    #[arg(long, short = 'n', default_value_t = 200, value_parser = clap::value_parser!(u32).range(1..=i64::from(MOST)))]
    limit: u32,
    /// Keep printing new lines.
    #[arg(long, short)]
    follow: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }
}

/// `project = "…"` of the floor.toml in this folder.
fn project_here() -> Option<String> {
    let text = std::fs::read_to_string("floor.toml").ok()?;
    let toml: toml::Value = toml::from_str(&text).ok()?;
    Some(toml.get("project")?.as_str()?.to_owned())
}

/// A term as the search reads it: one with spaces is a phrase.
fn term(t: &str) -> String {
    if !t.contains(char::is_whitespace) || t.contains('"') {
        return t.to_owned();
    }
    match t.split_once(':') {
        Some((field, value)) if !field.contains(char::is_whitespace) => {
            format!("{field}:\"{value}\"")
        }
        _ => format!("\"{t}\""),
    }
}

/// The path of a request for the last `back` of the project's lines.
fn path(project: &str, args: &LogsArgs, back: Duration, limit: u32) -> anyhow::Result<String> {
    let minutes = back.as_secs().div_ceil(60).max(1);
    let search: Vec<String> = args
        .search
        .iter()
        .map(|t| term(t))
        .chain(args.not.iter().map(|t| format!("-{}", term(t))))
        .collect();
    let mut url = reqwest::Url::parse("http://floor/v1/projects")?;
    url.path_segments_mut()
        .ok()
        .context("the path of the logs")?
        .extend([project, "logs"]);
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("minutes", &minutes.to_string())
            .append_pair("limit", &limit.to_string());
        if !search.is_empty() {
            q.append_pair("query", &search.join(" "));
        }
        if !args.level.is_empty() {
            let levels: Vec<&str> = args.level.iter().map(|l| l.name()).collect();
            q.append_pair("levels", &levels.join(","));
        }
        if !args.source.is_empty() {
            q.append_pair("sources", &args.source.join(","));
        }
    }
    Ok(format!(
        "{}?{}",
        url.path(),
        url.query().unwrap_or_default()
    ))
}

const AT: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z");

/// Fields that say where a line is from, which its other columns do.
const PLACE: [&str; 5] = ["unit", "container", "target", "project", "name"];

/// The line's fields worth a look: not the ones its message already has.
fn fields(l: &LogLine) -> String {
    l.fields
        .iter()
        .filter(|(k, v)| !PLACE.contains(&k.as_str()) && !l.message.contains(v.as_str()))
        .map(|(k, v)| {
            if v.contains(char::is_whitespace) {
                format!("{k}={v:?}")
            } else {
                format!("{k}={v}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn print(l: &LogLine, json: bool, colour: bool) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string(l)?);
        return Ok(());
    }
    let at = l.time.to_offset(time::UtcOffset::UTC).format(AT)?;
    let fields = fields(l);
    let gap = if fields.is_empty() { "" } else { "  " };
    if !colour {
        println!(
            "{at}  {:<5}  {}  {}{gap}{fields}",
            l.level, l.source, l.message
        );
        return Ok(());
    }
    let paint = match l.level.as_str() {
        "error" => "31",
        "warn" => "33",
        "info" => "32",
        _ => "2",
    };
    println!(
        "\x1b[2m{at}\x1b[0m  \x1b[{paint}m{:<5}\x1b[0m  \x1b[36m{}\x1b[0m  {}{gap}\x1b[2m{fields}\x1b[0m",
        l.level, l.source, l.message
    );
    Ok(())
}

/// The lines not printed yet, oldest first. Several can share a time, so those at the newest one
/// are remembered.
#[derive(Default)]
struct Seen {
    newest: Option<OffsetDateTime>,
    at_newest: HashSet<(String, String)>,
}

impl Seen {
    /// `lines` as the API gives them: newest first.
    fn new_of(&mut self, lines: Vec<LogLine>) -> Vec<LogLine> {
        let mut out = Vec::new();
        for l in lines.into_iter().rev() {
            let key = (l.source.clone(), l.message.clone());
            match self.newest {
                Some(t) if l.time < t || (l.time == t && self.at_newest.contains(&key)) => {
                    continue;
                }
                Some(t) if l.time == t => {}
                _ => {
                    self.newest = Some(l.time);
                    self.at_newest.clear();
                }
            }
            self.at_newest.insert(key);
            out.push(l);
        }
        out
    }
}

pub async fn logs(client: &Client, args: LogsArgs, json: bool) -> anyhow::Result<()> {
    let project = args
        .project
        .clone()
        .or_else(project_here)
        .context("which project? `floor logs <project>`, or project = \"…\" in floor.toml")?;
    if args.since > KEPT {
        bail!(
            "logs are kept 14 days: --since {} is further back",
            humantime::format_duration(args.since)
        );
    }
    let lines: Vec<LogLine> = client
        .get(&path(&project, &args, args.since, args.limit)?)
        .await?;
    if json && !args.follow {
        return print_json(&lines);
    }
    let colour = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    if lines.is_empty() && !json {
        eprintln!(
            "No lines match in the last {}.",
            humantime::format_duration(args.since)
        );
    }
    let mut seen = Seen::default();
    for l in seen.new_of(lines) {
        print(&l, json, colour)?;
    }
    if !args.follow {
        return Ok(());
    }
    let mut asked = OffsetDateTime::now_utc();
    let mut failing = false;
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        // Since the last answer, and a minute more for lines the journal wrote late.
        let now = OffsetDateTime::now_utc();
        let back = Duration::try_from(now - asked).unwrap_or_default() + Duration::from_secs(60);
        match client
            .get::<Vec<LogLine>>(&path(&project, &args, back.min(KEPT), MOST)?)
            .await
        {
            Ok(lines) => {
                (asked, failing) = (now, false);
                for l in seen.new_of(lines) {
                    print(&l, json, colour)?;
                }
            }
            // A restart or a lost connection: say so once, and keep asking.
            Err(e) if !failing => {
                eprintln!("{e:#}; trying again");
                failing = true;
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: i64, message: &str, fields: &[(&str, &str)]) -> LogLine {
        LogLine {
            time: OffsetDateTime::from_unix_timestamp(at).unwrap(),
            level: "info".into(),
            source: "api".into(),
            message: message.into(),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn follows_without_repeating_or_missing_lines() {
        let texts = |l: Vec<LogLine>| l.into_iter().map(|l| l.message).collect::<Vec<_>>();
        let mut seen = Seen::default();
        // Newest first, as the API answers.
        let first = vec![line(2, "b", &[]), line(1, "a", &[])];
        assert_eq!(texts(seen.new_of(first.clone())), ["a", "b"]);
        assert!(seen.new_of(first).is_empty());
        // Another at the newest time, then a newer one.
        let next = vec![line(3, "d", &[]), line(2, "c", &[]), line(2, "b", &[])];
        assert_eq!(texts(seen.new_of(next)), ["c", "d"]);
    }

    #[test]
    fn prints_the_fields_a_message_leaves_out() {
        let l = line(
            1,
            "GET /api/gates 500",
            &[
                ("unit", "floor-app@1.service"),
                ("method", "GET"),
                ("status", "500"),
                ("ms", "12.5"),
                ("error", "no route to host"),
            ],
        );
        assert_eq!(fields(&l), "error=\"no route to host\" ms=12.5");
    }

    #[test]
    fn terms_with_spaces_are_phrases() {
        assert_eq!(term("timeout"), "timeout");
        assert_eq!(term("timed out"), "\"timed out\"");
        assert_eq!(term("error:timed out"), "error:\"timed out\"");
        assert_eq!(term("trigger:\"job notify\""), "trigger:\"job notify\"");
    }
}
