//! A Floor device on Linux: claims itself, waits for approval if it has to, publishes
//! telemetry and health, answers commands, applies settings and takes updates.
//!
//! ```sh
//! FLOOR_PROJECT=sl FLOOR_HARDWARE_ID=SL-GW-0142 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
//!   cargo run -p usefloor-device --example sensor
//! ```
//!
//! `FLOOR_URL` defaults to a Floor on this machine (`http://127.0.0.1:8080`); `FLOOR_KEY` to
//! `./<hardware id>.key`.

use std::time::{Duration, Instant};

use floor_device::{Config, Device, DeviceKey, Event, OtaState};
use serde_json::json;

#[tokio::main]
async fn main() -> floor_device::Result<()> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let project = env("FLOOR_PROJECT").expect("set FLOOR_PROJECT");
    let hardware_id = env("FLOOR_HARDWARE_ID").expect("set FLOOR_HARDWARE_ID");
    let url = env("FLOOR_URL").unwrap_or_else(|| "http://127.0.0.1:8080".into());
    let key_path = env("FLOOR_KEY").unwrap_or_else(|| format!("./{hardware_id}.key"));

    let (key, made) = DeviceKey::load_or_create(&key_path)?;
    println!(
        "{} key {key_path}",
        if made { "made a new" } else { "using the" }
    );

    let mut config = Config::new(url, &project, &hardware_id)
        .kind(env("FLOOR_KIND").unwrap_or_else(|| "linux-example".into()))
        .firmware_version("example-0.1.0");
    if let Some(code) = env("FLOOR_CLAIM_CODE") {
        config = config.claim_code(code);
    }
    let device = Device::new(config, key)?;

    let claim = device.claim().await?;
    println!(
        "claimed {project}/{hardware_id}: {:?}, key {}",
        claim.status, claim.key_fingerprint
    );

    // Waits (asking every two minutes) until an operator lets it in, if it has to.
    let mut conn = device.connect_when_approved().await?;
    let started = Instant::now();
    let mut every = Duration::from_secs(10);
    let mut tick = tokio::time::interval(every);
    let mut n = 0u64;

    loop {
        tokio::select! {
            _ = tick.tick() => {
                if !conn.is_connected() {
                    continue; // nothing is queued while the connection is down
                }
                n += 1;
                let readings = json!({ "temp_c": 20.0 + (n % 50) as f64 / 10.0, "lamps_on": n % 9 });
                match conn.telemetry(&readings).await {
                    Ok(()) => println!("telemetry {readings}"),
                    Err(e) => println!("telemetry not sent: {e}"),
                }
                if n % 6 == 1 {
                    let _ = conn.health(&json!({ "uptime_s": started.elapsed().as_secs() })).await;
                }
            }
            event = conn.next() => {
                let Some(event) = event else { break };
                match event {
                    Event::Connected => println!("connected"),
                    Event::Disconnected { reason } => println!("disconnected: {reason}"),
                    Event::Command(cmd) => {
                        println!("command {} {}", cmd.name, cmd.args);
                        match cmd.name.as_str() {
                            "relay.set" => {
                                let (Some(switch), Some(on)) = (cmd.args["switch"].as_i64(), cmd.args["on"].as_bool()) else {
                                    cmd.fail("relay.set takes {\"switch\": n, \"on\": true|false}").await?;
                                    continue;
                                };
                                cmd.ack(json!({ "switch": switch, "state": if on { "on" } else { "off" } })).await?;
                            }
                            "ping" => cmd.ack("pong").await?,
                            _ => cmd.fail("unknown command").await?,
                        }
                    }
                    Event::Config(desired) => {
                        println!("config v{} {:?}", desired.version, desired.config);
                        if let Some(s) = desired.config.get("telemetry_interval_s").and_then(|v| v.as_u64()) {
                            every = Duration::from_secs(s.max(1));
                            tick = tokio::time::interval(every);
                        }
                        desired.report_applied().await?;
                    }
                    Event::Ota(Some(offer)) => {
                        println!("update offered: {} {} {} ({} bytes)", offer.kind, offer.target, offer.version, offer.size);
                        // A real device streams offer.url to its spare partition, checks it with
                        // offer.verify(&data, &its_release_key), installs, reboots, and reports
                        // Installed once the new image runs. This example only acts it out.
                        offer.report(OtaState::Downloading(Some(0))).await?;
                        match offer.download().await {
                            Ok(_) => {
                                offer.report(OtaState::Installing).await?;
                                offer.report(OtaState::Installed(offer.version.clone())).await?;
                            }
                            Err(e) => offer.report(OtaState::Failed(e.to_string())).await?,
                        }
                    }
                    Event::Revoked => {
                        println!("revoked: claim again after a factory reset");
                        break;
                    }
                    _ => {}
                }
            }
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    conn.close().await;
    Ok(())
}
