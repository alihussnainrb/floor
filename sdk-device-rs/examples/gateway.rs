//! A gateway speaking for the nodes behind it (here, made-up radio switches): each node is its
//! own device in Floor, with its own key, claim, token and connection.
//!
//! ```sh
//! FLOOR_PROJECT=sl FLOOR_NODES=SL-SW-0001,SL-SW-0002 FLOOR_CLAIM_CODE=K4M7-77Q2-X9AB \
//!   cargo run -p usefloor-device --example gateway
//! ```
//!
//! Nodes without a claim code (all but the first, here) wait for an operator to let them in.
//! Keys go in `FLOOR_KEYS` (`./keys` by default).

use std::time::Duration;

use floor_device::{Config, Event, Gateway};
use serde_json::json;

#[tokio::main]
async fn main() -> floor_device::Result<()> {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let project = env("FLOOR_PROJECT").expect("set FLOOR_PROJECT");
    let url = env("FLOOR_URL").unwrap_or_else(|| "http://127.0.0.1:8080".into());
    let nodes = env("FLOOR_NODES").unwrap_or_else(|| "NODE-1,NODE-2".into());
    let mut code = env("FLOOR_CLAIM_CODE");

    let mut gw = Gateway::new(env("FLOOR_KEYS").unwrap_or_else(|| "./keys".into()));
    for node in nodes.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let mut config = Config::new(&url, &project, node)
            .kind("radio-switch")
            .approval_retry(Duration::from_secs(30));
        if let Some(c) = code.take() {
            config = config.claim_code(c);
        }
        let claim = gw.add(config).await?;
        println!("{node}: {:?}, key {}", claim.status, claim.key_fingerprint);
    }

    let mut tick = tokio::time::interval(Duration::from_secs(15));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                // Readings the gateway collected over the radio, published as each node.
                for node in gw.children().map(str::to_owned).collect::<Vec<_>>() {
                    if let Some(p) = gw.publisher(&node) && p.is_connected() {
                        let _ = p.telemetry(&json!({ "lamps_on": 1 })).await;
                    }
                }
            }
            next = gw.next() => {
                let Some((node, event)) = next else { break };
                match event {
                    Event::Connected => println!("{node}: connected"),
                    Event::Waiting => println!("{node}: waiting for approval"),
                    Event::Disconnected { reason } => println!("{node}: disconnected: {reason}"),
                    Event::Command(cmd) => {
                        // Send it to the node over the radio here, then answer for the node.
                        println!("{node}: command {} {}", cmd.name, cmd.args);
                        cmd.ack(json!({ "relayed": true })).await?;
                    }
                    Event::Config(desired) => desired.report_applied().await?,
                    Event::Revoked => {
                        println!("{node}: revoked");
                        gw.remove(&node).await;
                    }
                    _ => {}
                }
            }
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    gw.close().await;
    Ok(())
}
