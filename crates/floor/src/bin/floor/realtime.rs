//! `floor realtime`: watch a project's realtime channels, publish to `app:` channels, say who may
//! listen, and see the MQTT bridge's state.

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
        /// Only to this organization's members (its id or slug).
        #[arg(long)]
        org: Option<String>,
    },
    /// Show who may listen to what, or change it for devices and undeclared channels.
    Access {
        project: String,
        /// Who hears devices and mqtt: channels: org (only their organization's devices), all
        /// or none.
        #[arg(long)]
        devices: Option<String>,
        /// app: channels nobody declared: declared (refused) or open (any signed-in user).
        #[arg(long)]
        undeclared: Option<String>,
    },
    /// Let signed-in users listen on app:<name>. For a backend that isn't on the Floor
    /// framework, which declares its own with `floor::channel!`.
    Declare {
        project: String,
        /// The channel, without app:.
        name: String,
        /// Only people whose organization role allows this, e.g. tickets:read.
        #[arg(long)]
        can: Option<String>,
        /// Only people with this project role; repeat for several.
        #[arg(long = "role")]
        roles: Vec<String>,
        /// Messages go to one organization at a time (publish them with its id).
        #[arg(long)]
        org: bool,
    },
    /// Take back a channel made with `declare`.
    Undeclare { project: String, name: String },
}

fn settings_path(project: &str) -> String {
    format!("/v1/projects/{project}/realtime/settings")
}

/// The channels declared in the settings (not by the backend), as the settings take them.
fn declared_here(settings: &Value) -> Vec<Value> {
    settings["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["from_settings"] == true)
        .cloned()
        .collect()
}

fn print_access(s: &Value) {
    println!(
        "Devices     {}",
        match s["device_channels"].as_str() {
            Some("org") => "each organization hears its own",
            Some("all") => "every signed-in user hears every device",
            Some("none") => "signed-in users hear none",
            _ => "?",
        }
    );
    println!(
        "Undeclared  {}",
        if s["app_channels"] == "open" {
            "open to every signed-in user"
        } else {
            "refused"
        }
    );
    let channels = s["channels"].as_array().cloned().unwrap_or_default();
    if channels.is_empty() {
        println!("Channels    none declared");
        return;
    }
    println!();
    let rows: Vec<[String; 4]> = channels
        .iter()
        .map(|c| {
            let mut who: Vec<&str> = c["roles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            who.extend(c["permission"].as_str());
            [
                format!("app:{}", c["name"].as_str().unwrap_or("?")),
                if who.is_empty() {
                    "anyone signed in".into()
                } else {
                    who.join(", ")
                },
                if c["org"] == true {
                    "one organization".into()
                } else {
                    "everyone listening".into()
                },
                if c["from_settings"] == true {
                    "settings".into()
                } else {
                    "backend".into()
                },
            ]
        })
        .collect();
    crate::print_table(["CHANNEL", "WHO LISTENS", "GOES TO", "DECLARED BY"], &rows);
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
            org,
        } => {
            let data: Value = serde_json::from_str(&data)
                .map_err(|e| anyhow::anyhow!("--data must be JSON: {e}"))?;
            let r: Value = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/realtime/publish"),
                    &json!({ "channel": channel, "data": data, "org": org }),
                )
                .await?;
            if json_out {
                return print_json(&r);
            }
            println!("Delivered to {} listeners", r["delivered"]);
        }
        RealtimeCmd::Access {
            project,
            devices,
            undeclared,
        } => {
            let path = settings_path(&project);
            let s: Value = if devices.is_some() || undeclared.is_some() {
                let body = json!({ "device_channels": devices, "app_channels": undeclared });
                client.call(Method::PUT, &path, &body).await?
            } else {
                client.get(&path).await?
            };
            if json_out {
                return print_json(&s);
            }
            print_access(&s);
        }
        RealtimeCmd::Declare {
            project,
            name,
            can,
            roles,
            org,
        } => {
            let path = settings_path(&project);
            let name = name.strip_prefix("app:").unwrap_or(&name).to_owned();
            let mut channels = declared_here(&client.get(&path).await?);
            channels.retain(|c| c["name"] != name.as_str());
            channels.push(json!({ "name": name, "permission": can, "roles": roles, "org": org }));
            let s: Value = client
                .call(Method::PUT, &path, &json!({ "channels": channels }))
                .await?;
            if json_out {
                return print_json(&s);
            }
            print_access(&s);
        }
        RealtimeCmd::Undeclare { project, name } => {
            let path = settings_path(&project);
            let name = name.strip_prefix("app:").unwrap_or(&name).to_owned();
            let mut channels = declared_here(&client.get(&path).await?);
            let before = channels.len();
            channels.retain(|c| c["name"] != name.as_str());
            if channels.len() == before {
                anyhow::bail!("app:{name} isn't declared in {project}'s settings");
            }
            let s: Value = client
                .call(Method::PUT, &path, &json!({ "channels": channels }))
                .await?;
            if json_out {
                return print_json(&s);
            }
            print_access(&s);
        }
    }
    Ok(())
}
