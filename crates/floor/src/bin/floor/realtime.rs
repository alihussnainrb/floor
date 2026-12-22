//! `floor realtime`: watch a project's realtime channels, publish to `app:` channels, and see the
//! MQTT bridge's state.

use clap::Subcommand;
use reqwest::Method;
use serde_json::{Value, json};

use crate::client::Client;
use crate::print_json;

#[derive(Subcommand)]
pub enum RealtimeCmd {
    /// The MQTT bridge and open realtime connections.
    Status,
    /// Print messages as they arrive (Ctrl-C to stop).
    Watch {
        project: String,
        /// Comma-separated: devices, app:<name>, mqtt:<topic filter>.
        #[arg(long, default_value = "devices")]
        channels: String,
    },
    /// Send JSON to everyone listening on an app:<name> channel.
    Publish {
        project: String,
        channel: String,
        #[arg(long, default_value = "{}")]
        data: String,
    },
}

pub async fn realtime(client: &Client, cmd: RealtimeCmd, json_out: bool) -> anyhow::Result<()> {
    match cmd {
        RealtimeCmd::Status => {
            let s: Value = client.get("/v1/admin/realtime").await?;
            if json_out {
                return print_json(&s);
            }
            let b = &s["bridge"];
            if b["configured"] != true {
                println!("MQTT bridge   off (no [realtime] in floord's config)");
            } else if b["connected"] == true {
                println!(
                    "MQTT bridge   connected · {} messages since start",
                    b["messages"]
                );
            } else {
                println!(
                    "MQTT bridge   NOT connected: {}",
                    b["last_error"].as_str().unwrap_or("connecting…")
                );
            }
            let conns = s["hub"]["connections"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if conns.is_empty() {
                println!("Listeners     none");
            }
            for c in conns {
                println!(
                    "Listeners     {}: {}",
                    c["project"].as_str().unwrap_or("?"),
                    c["connections"]
                );
            }
        }
        RealtimeCmd::Watch { project, channels } => {
            let mut res = client
                .stream(&format!(
                    "/v1/projects/{project}/realtime/sse?channels={}",
                    channels.replace('+', "%2B").replace('#', "%23")
                ))
                .await?;
            eprintln!("Watching {project}: {channels} (Ctrl-C to stop)");
            let mut buf = String::new();
            while let Some(chunk) = res.chunk().await? {
                buf.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(i) = buf.find('\n') {
                    let line: String = buf.drain(..=i).collect();
                    if let Some(data) = line.trim_end().strip_prefix("data:") {
                        let v: Value = serde_json::from_str(data.trim()).unwrap_or(Value::Null);
                        if json_out {
                            println!("{}", v);
                        } else {
                            println!("{}  {}", v["channel"].as_str().unwrap_or("?"), v["data"]);
                        }
                    }
                }
            }
        }
        RealtimeCmd::Publish {
            project,
            channel,
            data,
        } => {
            let data: Value = serde_json::from_str(&data)
                .map_err(|e| anyhow::anyhow!("--data must be JSON: {e}"))?;
            let r: Value = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/realtime/publish"),
                    &json!({ "channel": channel, "data": data }),
                )
                .await?;
            if json_out {
                return print_json(&r);
            }
            println!("Delivered to {} listeners", r["delivered"]);
        }
    }
    Ok(())
}
