//! `floor maps`: Inlights Maps on Floor. Its status, map data versions, owners, keys and the
//! platform's signals.

use std::time::Duration;

use clap::{Subcommand, ValueEnum};
use reqwest::Method;
use serde_json::{Value, json};

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum MapsCmd {
    /// Map data, services, layers, things, keys.
    Status,
    /// Map data versions: on the server, in blob storage, and a switch in progress.
    Data,
    /// Start using a map data version (fetched from blob storage first if needed).
    Use {
        version: String,
        /// Return at once instead of following the switch.
        #[arg(long)]
        no_wait: bool,
    },
    /// Owners: whose layers and keys they are, and their Floor projects.
    Owners,
    /// Link an owner to a Floor project ("" unlinks); its changes then reach that project's
    /// realtime hub.
    Link { owner: String, project: String },
    /// Map keys.
    #[command(subcommand)]
    Keys(KeysCmd),
    /// Seed the signalised junctions from the map data's lights.json.
    SeedSignals,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum KeyKind {
    Server,
    Browser,
    Public,
}

#[derive(Subcommand)]
pub enum KeysCmd {
    /// Every key, working or not.
    List,
    /// A new key; its secret is shown once.
    Create {
        owner: String,
        name: String,
        #[arg(long, value_enum)]
        kind: KeyKind,
        /// Sites a browser or public key works from (https://app.example.com, https://*.example.com).
        #[arg(long = "origin")]
        origins: Vec<String>,
        /// Also from requests that name no site (apps, scripts).
        #[arg(long)]
        allow_no_origin: bool,
        /// Requests a minute.
        #[arg(long)]
        rpm: Option<i32>,
    },
    /// A new secret; the old one works for 24 more hours.
    Rotate { id: String },
    /// Stop a key now.
    Revoke { id: String },
}

fn s(v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / f64::from(1u32 << 20)),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

pub async fn maps(client: &Client, cmd: MapsCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        MapsCmd::Status => {
            let r: Value = client.get("/v1/maps/status").await?;
            if json {
                return print_json(&r);
            }
            let d = &r["data"];
            if d["ok"] == true {
                println!("map data   {} ({})", s(&d["version"]), s(&d["dir"]));
                if let Some(e) = d["tiles_error"].as_str() {
                    println!("           no basemap tiles: {e}");
                }
                if let Some(e) = d["sprite_error"].as_str() {
                    println!("           our icons not merged: {e}");
                }
            } else {
                println!("map data   none: {}", s(&d["error"]));
            }
            let sv = &r["services"];
            println!(
                "services   tiles {}, routing {}, search {}",
                s(&sv["tiles"]),
                s(&sv["routing"]),
                s(&sv["search"])
            );
            println!(
                "serving    {} at {}",
                r["hostnames"]
                    .as_array()
                    .map(|h| h.iter().map(s).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default(),
                s(&r["public_url"])
            );
            println!(
                "           {} layers, {} things, {} working keys, {} live listeners",
                r["layers"], r["things"], r["keys"], r["live_listeners"]
            );
        }
        MapsCmd::Data => {
            let r: Value = client.get("/v1/maps/data").await?;
            if json {
                return print_json(&r);
            }
            let current = r["current"].as_str().unwrap_or("");
            let local: Vec<&str> = r["local"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut rows: Vec<[String; 3]> = Vec::new();
            for v in r["stored"].as_array().into_iter().flatten() {
                let name = v["version"].as_str().unwrap_or_default();
                let mut where_ = vec!["stored".to_owned()];
                if local.contains(&name) {
                    where_.push("on server".into());
                }
                if name == current {
                    where_.push("current".into());
                }
                rows.push([
                    name.into(),
                    size(v["size"].as_u64().unwrap_or(0)),
                    where_.join(", "),
                ]);
            }
            for l in &local {
                if !rows.iter().any(|r| r[0] == *l) {
                    let mut w = "on server".to_owned();
                    if *l == current {
                        w.push_str(", current");
                    }
                    rows.push([(*l).into(), "—".into(), w]);
                }
            }
            rows.sort_by(|a, b| b[0].cmp(&a[0]));
            if rows.is_empty() {
                println!(
                    "No map data versions. Upload one as maps-data/<version>.tar to the data project."
                );
            } else {
                print_table(["VERSION", "SIZE", "WHERE"], &rows);
            }
            if let Some(sw) = r["switching"].as_object() {
                println!(
                    "\nSwitching to {}: {}{}",
                    s(&sw["version"]),
                    s(&sw["stage"]),
                    sw.get("error")
                        .and_then(Value::as_str)
                        .map(|e| format!(" ({e})"))
                        .unwrap_or_default()
                );
            }
        }
        MapsCmd::Use { version, no_wait } => {
            let r: Value = client
                .post_empty(&format!("/v1/maps/data/{version}/use"))
                .await?;
            if no_wait {
                return if json {
                    print_json(&r)
                } else {
                    println!("Switching to {version}; `floor maps data` follows it.");
                    Ok(())
                };
            }
            let mut last = String::new();
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let d: Value = client.get("/v1/maps/data").await?;
                let sw = &d["switching"];
                let stage = sw["stage"].as_str().unwrap_or_default().to_owned();
                let line = match (sw["bytes"].as_u64(), sw["total"].as_u64()) {
                    (Some(b), Some(t)) if stage == "downloading" && t > 0 => {
                        format!("downloading {} of {}", size(b), size(t))
                    }
                    _ => stage.clone(),
                };
                if line != last && !json {
                    println!("{line}");
                    last = line;
                }
                match stage.as_str() {
                    "done" => {
                        if json {
                            print_json(sw)?;
                        } else {
                            println!("Now serving map data {version}.");
                        }
                        return Ok(());
                    }
                    "failed" => anyhow::bail!("switching failed: {}", s(&sw["error"])),
                    _ => {}
                }
            }
        }
        MapsCmd::Owners => {
            let r: Value = client.get("/v1/maps/owners").await?;
            if json {
                return print_json(&r);
            }
            let rows: Vec<[String; 3]> = r["owners"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| [s(&o["id"]), s(&o["name"]), s(&o["project"])])
                .collect();
            print_table(["OWNER", "NAME", "PROJECT"], &rows);
        }
        MapsCmd::Link { owner, project } => {
            let r: Value = client
                .call(
                    Method::PATCH,
                    &format!("/v1/maps/owners/{owner}"),
                    &json!({"project": project}),
                )
                .await?;
            if json {
                return print_json(&r);
            }
            match r["owner"]["project"].as_str() {
                Some(p) => println!("{owner} is now project {p}'s."),
                None => println!("{owner} is linked to no project."),
            }
        }
        MapsCmd::Keys(cmd) => keys(client, cmd, json).await?,
        MapsCmd::SeedSignals => {
            let r: Value = client
                .post_empty("/v1/maps/layers/maps.signals/seed")
                .await?;
            if json {
                return print_json(&r);
            }
            let res = &r["result"];
            println!(
                "{} lights make {} junctions: {} added, {} changed, {} removed, {} unchanged.",
                r["lights"],
                r["junctions"],
                res["added"],
                res["changed"],
                res["removed"],
                res["unchanged"]
            );
        }
    }
    Ok(())
}

async fn keys(client: &Client, cmd: KeysCmd, json: bool) -> anyhow::Result<()> {
    let shown = |r: &Value| -> anyhow::Result<()> {
        if json {
            return print_json(r);
        }
        let k = &r["key"];
        println!(
            "{} key {} for {} ({})",
            s(&k["kind"]),
            s(&k["name"]),
            s(&k["owner_name"]),
            s(&k["id"])
        );
        if let Some(secret) = r["secret"].as_str() {
            println!("\n  {secret}\n\nThis is the only time it is shown.");
        }
        if let Some(t) = r["old_stops_at"].as_str() {
            println!("The old secret works until {t}.");
        }
        Ok(())
    };
    match cmd {
        KeysCmd::List => {
            let r: Value = client.get("/v1/maps/keys").await?;
            if json {
                return print_json(&r);
            }
            let rows: Vec<[String; 7]> = r["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|k| {
                    [
                        s(&k["id"]),
                        s(&k["owner"]),
                        s(&k["name"]),
                        s(&k["kind"]),
                        s(&k["prefix"]),
                        s(&k["rpm"]),
                        if k["working"] == true {
                            s(&k["last_used_at"])
                        } else {
                            "stopped".into()
                        },
                    ]
                })
                .collect();
            print_table(
                ["ID", "OWNER", "NAME", "KIND", "PREFIX", "RPM", "LAST USED"],
                &rows,
            );
        }
        KeysCmd::Create {
            owner,
            name,
            kind,
            origins,
            allow_no_origin,
            rpm,
        } => {
            let kind = match kind {
                KeyKind::Server => "server",
                KeyKind::Browser => "browser",
                KeyKind::Public => "public",
            };
            let r: Value = client
                .call(
                    Method::POST,
                    "/v1/maps/keys",
                    &json!({"owner": owner, "name": name, "kind": kind, "origins": origins,
                            "allow_no_origin": allow_no_origin, "rpm": rpm}),
                )
                .await?;
            shown(&r)?;
        }
        KeysCmd::Rotate { id } => {
            let r: Value = client
                .post_empty(&format!("/v1/maps/keys/{id}/rotate"))
                .await?;
            shown(&r)?;
        }
        KeysCmd::Revoke { id } => {
            let r: Value = client
                .post_empty(&format!("/v1/maps/keys/{id}/revoke"))
                .await?;
            if json {
                return print_json(&r);
            }
            println!("Key {id} stopped.");
        }
    }
    Ok(())
}
