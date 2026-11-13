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
        /// read: GET only. write: whatever you can do.
        #[arg(long, value_enum, default_value_t = Scope::Read)]
        scope: Scope,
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

#[derive(Deserialize, serde::Serialize)]
struct Token {
    id: String,
    email: String,
    name: String,
    prefix: String,
    scope: String,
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
                        t.scope.clone(),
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
                    "SCOPE",
                    "LAST USED",
                    "EXPIRES",
                    "TOKEN",
                ],
                &rows,
            );
        }
        TokensCmd::Create { name, scope, days } => {
            let made: Value = client
                .call(
                    Method::POST,
                    "/v1/access-tokens",
                    &json!({
                        "name": name,
                        "scope": match scope { Scope::Read => "read", Scope::Write => "write" },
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
         `floor tokens create \"<name>\" --scope read|write` in the FLOOR_TOKEN environment variable.\n"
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
