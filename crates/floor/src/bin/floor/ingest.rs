//! `floor ingest`: rules that turn device messages into rows in a project's database.

use anyhow::{Context, bail};
use clap::Subcommand;
use floor::api::{IngestColumn, IngestRule, PutIngestRule, TestIngest};
use reqwest::Method;
use serde_json::Value;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum IngestCmd {
    /// Every rule (or one project's), with rows written and errors.
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// Create or replace a rule; Floor creates the table (a hypertable with TimescaleDB).
    Set {
        project: String,
        name: String,
        /// MQTT filter in the project's prefix, e.g. sl/+/telemetry.
        #[arg(long)]
        topic: String,
        #[arg(long)]
        table: String,
        /// `name:type[:field]`, e.g. lux:double or temp_c:double:sensors.temp; repeat.
        #[arg(long = "column", required = true)]
        columns: Vec<String>,
        /// Payload field with the reading's time (epoch s/ms or RFC 3339).
        #[arg(long)]
        time_field: Option<String>,
        #[arg(long)]
        retention_days: Option<i32>,
        /// Save it without ingesting yet.
        #[arg(long)]
        disabled: bool,
    },
    /// Show the row a payload would become, without writing it.
    Test {
        project: String,
        name: String,
        #[arg(long)]
        topic: String,
        #[arg(long)]
        payload: String,
    },
    /// Stop ingesting (the table and its rows stay).
    Delete { project: String, name: String },
}

fn parse_column(s: &str) -> anyhow::Result<IngestColumn> {
    let mut parts = s.splitn(3, ':');
    let (Some(name), Some(kind)) = (parts.next(), parts.next()) else {
        bail!("--column {s:?} must be name:type or name:type:field");
    };
    Ok(IngestColumn {
        name: name.to_owned(),
        kind: kind.to_owned(),
        field: parts.next().map(str::to_owned),
    })
}

fn show(r: &IngestRule) {
    println!(
        "{}/{}  {} -> {}  ({})",
        r.project,
        r.name,
        r.topic,
        r.table,
        if r.enabled { "on" } else { "off" }
    );
    for c in &r.columns {
        println!(
            "  {} {}{}",
            c.name,
            c.kind,
            c.field
                .as_ref()
                .map(|f| format!(" from {f}"))
                .unwrap_or_default()
        );
    }
    if let Some(d) = r.retention_days {
        println!("  keep {d} days");
    }
}

pub async fn ingest(client: &Client, cmd: IngestCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        IngestCmd::List { project } => {
            let list: Vec<IngestRule> = match &project {
                Some(p) => client.get(&format!("/v1/projects/{p}/ingest")).await?,
                None => client.get("/v1/admin/ingest").await?,
            };
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|r| {
                    [
                        format!("{}/{}", r.project, r.name),
                        format!("{} -> {}", r.topic, r.table),
                        r.rows.to_string(),
                        r.last_row_at
                            .and_then(|t| t.format(&Rfc3339).ok())
                            .unwrap_or_else(|| "—".into()),
                        match (&r.last_error, r.rejected) {
                            (Some(e), n) if n > 0 => format!("{n} rejected · {e}"),
                            _ if !r.enabled => "off".into(),
                            _ => "ok".into(),
                        },
                    ]
                })
                .collect();
            print_table(
                ["RULE", "FROM -> TABLE", "ROWS", "LAST ROW", "STATUS"],
                &rows,
            );
        }
        IngestCmd::Set {
            project,
            name,
            topic,
            table,
            columns,
            time_field,
            retention_days,
            disabled,
        } => {
            let columns = columns
                .iter()
                .map(|c| parse_column(c))
                .collect::<anyhow::Result<Vec<_>>>()?;
            let r: IngestRule = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/ingest/{name}"),
                    &PutIngestRule {
                        topic,
                        table,
                        columns,
                        time_field,
                        retention_days,
                        enabled: !disabled,
                    },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            show(&r);
        }
        IngestCmd::Test {
            project,
            name,
            topic,
            payload,
        } => {
            let payload: Value =
                serde_json::from_str(&payload).context("--payload must be JSON")?;
            let row: Value = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/ingest/{name}/test"),
                    &TestIngest { topic, payload },
                )
                .await?;
            print_json(&row)?;
        }
        IngestCmd::Delete { project, name } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/ingest/{name}"),
                    None,
                )
                .await?;
            println!("Deleted {project}/{name}; its table and rows stay");
        }
    }
    Ok(())
}
