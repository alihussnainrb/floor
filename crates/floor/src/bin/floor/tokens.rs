//! `floor tokens`: personal access tokens for scripts, CI and AI tools; and `floor mcp config`,
//! the setup for Claude Code, Codex and other MCP clients.

use anyhow::bail;
use clap::{Subcommand, ValueEnum};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum TokensCmd {
    /// Every operator's tokens (or only yours with --mine).
    List {
        #[arg(long)]
        mine: bool,
    },
    /// Make a token for yourself. The secret is shown once.
    Create {
        /// What it's for, e.g. "Claude Code on my laptop".
        name: String,
        /// Everywhere: read (GET only) or write (whatever you can do). Ignored with --area.
        #[arg(long, value_enum, default_value_t = Scope::Read)]
        scope: Scope,
        /// Only this area, as AREA or AREA:read|write (read when left out); repeat for more.
        /// Areas: packages, deploys, data, devices, messages, maps, watch, platform.
        /// E.g. `--area packages:write` for a token that only publishes the CLI's releases.
        #[arg(long = "area", value_parser = parse_area)]
        areas: Vec<(String, String)>,
        /// Only this project (its slug); repeat for more. The CLI's releases aren't any project's.
        #[arg(long = "project")]
        projects: Vec<String>,
        /// Days until it stops working (leave out for never).
        #[arg(long)]
        days: Option<u32>,
    },
    /// Stop a token now (yours or a leaked one of another operator's).
    Revoke { id: String },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Scope {
    Read,
    Write,
}

const AREAS: [&str; 8] = [
    "packages", "deploys", "data", "devices", "messages", "maps", "watch", "platform",
];

fn parse_area(s: &str) -> Result<(String, String), String> {
    let (area, level) = s.split_once(':').unwrap_or((s, "read"));
    if !AREAS.contains(&area) {
        return Err(format!("no area {area}; areas are {}", AREAS.join(", ")));
    }
    if !matches!(level, "read" | "write") {
        return Err(format!("{level}: say read or write"));
    }
    Ok((area.to_owned(), level.to_owned()))
}

/// What a token reaches, in one line: `everything:write`, or `packages:write, watch:read`,
/// then the projects it's limited to.
fn reach(t: &Token) -> String {
    let areas = match &t.areas {
        Some(a) => a
            .iter()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect::<Vec<_>>()
            .join(", "),
        None => format!("everything:{}", t.scope),
    };
    match &t.projects {
        Some(p) => format!("{areas} (only {})", p.join(", ")),
        None => areas,
    }
}

#[derive(Deserialize, serde::Serialize)]
struct Token {
    id: String,
    email: String,
    name: String,
    prefix: String,
    scope: String,
    #[serde(default)]
    areas: Option<std::collections::BTreeMap<String, String>>,
    #[serde(default)]
    projects: Option<Vec<String>>,
    created_at: String,
    last_used_at: Option<String>,
    expires_at: Option<String>,
    revoked_at: Option<String>,
}

fn day(t: &Option<String>) -> String {
    t.as_deref()
        .map(|s| s.get(..10).unwrap_or(s).to_owned())
        .unwrap_or_else(|| "-".into())
}

pub async fn tokens(client: &Client, cmd: TokensCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        TokensCmd::List { mine } => {
            let path = if mine {
                "/v1/access-tokens?mine=true"
            } else {
                "/v1/access-tokens"
            };
            let list: Vec<Token> = client.get(path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 7]> = list
                .iter()
                .map(|t| {
                    [
                        t.id.clone(),
                        t.name.clone(),
                        t.email.clone(),
                        reach(t),
                        day(&t.last_used_at),
                        day(&t.expires_at),
                        if t.revoked_at.is_some() {
                            "revoked".into()
                        } else {
                            t.prefix.clone()
                        },
                    ]
                })
                .collect();
            print_table(
                [
                    "ID",
                    "NAME",
                    "OPERATOR",
                    "REACHES",
                    "LAST USED",
                    "EXPIRES",
                    "TOKEN",
                ],
                &rows,
            );
        }
        TokensCmd::Create {
            name,
            scope,
            areas,
            projects,
            days,
        } => {
            let areas: Option<serde_json::Map<String, Value>> = (!areas.is_empty()).then(|| {
                areas
                    .into_iter()
                    .map(|(a, l)| (a, Value::from(l)))
                    .collect()
            });
            let made: Value = client
                .call(
                    Method::POST,
                    "/v1/access-tokens",
                    &json!({
                        "name": name,
                        "scope": match scope { Scope::Read => "read", Scope::Write => "write" },
                        "areas": areas,
                        "projects": (!projects.is_empty()).then_some(projects),
                        "expires_in_days": days,
                    }),
                )
                .await?;
            if json {
                return print_json(&made);
            }
            let Some(secret) = made["secret"].as_str() else {
                bail!("floord didn't return the token");
            };
            println!("{secret}");
            eprintln!(
                "\nThat's the only time it's shown. Use it as FLOOR_TOKEN, or see `floor mcp config`."
            );
        }
        TokensCmd::Revoke { id } => {
            let t: Token = client
                .call(
                    Method::DELETE,
                    &format!("/v1/access-tokens/{id}"),
                    &json!({}),
                )
                .await?;
            if json {
                return print_json(&t);
            }
            println!("Revoked {} ({})", t.name, t.email);
        }
    }
    Ok(())
}

#[derive(Subcommand)]
pub enum McpCmd {
    /// Print how to connect an AI tool to Floor's MCP server.
    Config {
        /// Which tool (all of them when left out).
        #[arg(long, value_enum)]
        tool: Option<Tool>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Tool {
    Claude,
    Codex,
    Cursor,
    Other,
}

pub fn mcp(endpoint: &str, cmd: McpCmd) -> anyhow::Result<()> {
    let McpCmd::Config { tool } = cmd;
    let url = format!("{}/mcp", endpoint.trim_end_matches('/'));
    let show = |t: Tool| tool.is_none_or(|x| x == t);
    println!("Floor's MCP server: {url}");
    println!(
        "Sign in with OAuth (the tool opens a browser; operators only), or with a token from\n\
         `floor tokens create \"<name>\" --scope read|write` (or only some areas, `--area watch`)\n\
         in the FLOOR_TOKEN environment variable.\n"
    );
    if show(Tool::Claude) {
        println!("# Claude Code (OAuth: run /mcp in Claude Code and choose Authenticate)");
        println!("claude mcp add --transport http floor {url}");
        println!("# …or with a token:");
        println!(
            "claude mcp add --transport http floor {url} --header \"Authorization: Bearer $FLOOR_TOKEN\"\n"
        );
    }
    if show(Tool::Codex) {
        println!("# Codex: ~/.codex/config.toml");
        println!("[mcp_servers.floor]");
        println!("url = \"{url}\"");
        println!("bearer_token_env_var = \"FLOOR_TOKEN\"");
        println!("# …or leave out bearer_token_env_var and run: codex mcp login floor\n");
    }
    if show(Tool::Cursor) {
        println!("# Cursor: ~/.cursor/mcp.json");
        println!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "mcpServers": { "floor": {
                    "url": url,
                    "headers": { "Authorization": "Bearer ${env:FLOOR_TOKEN}" }
                }}
            }))?
        );
    }
    if show(Tool::Other) {
        println!("# Any MCP client: Streamable HTTP at {url}");
        println!("#   header Authorization: Bearer <token>, or OAuth discovery from the 401's");
        println!("#   WWW-Authenticate (protected-resource metadata, RFC 9728).");
    }
    Ok(())
}
