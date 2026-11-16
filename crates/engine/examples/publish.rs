//! Publishes MQTT messages or enqueues a job through floord's engine, as a backend would: for
//! end-to-end checks of other backends.
//!
//! ```text
//! FLOOR_LINK=… FLOOR_LINK_TOKEN=… cargo run -p floor-engine --example publish -- mqtt dev-1/events '{"…"}'
//! FLOOR_LINK=… FLOOR_LINK_TOKEN=… cargo run -p floor-engine --example publish -- job receipts '{"visit":1}'
//! FLOOR_LINK=… FLOOR_LINK_TOKEN=… cargo run -p floor-engine --example publish -- call '{"DeviceGet":{"device":"dev-1"}}'
//! ```

use floor::link::{Call, Client, Hello, VERSION};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: publish mqtt <topic> <json> | publish job <queue> <json> | publish call <call as JSON>";
    let (what, target, json) = match args.as_slice() {
        [what, target, json] => (what.clone(), target.clone(), json.clone()),
        [what, call] if what == "call" => (what.clone(), String::new(), call.clone()),
        _ => anyhow::bail!(usage),
    };
    let hello = Hello {
        version: VERSION,
        token: std::env::var("FLOOR_LINK_TOKEN")?,
        triggers: vec![],
        name: "publish".into(),
        pid: std::process::id(),
    };
    let (c, _rx) = Client::connect(&std::env::var("FLOOR_LINK")?, hello).await?;
    let reply = match what.as_str() {
        "mqtt" => {
            c.call(Call::MqttPublish {
                topic: target,
                payload: json.into_bytes(),
                retain: false,
            })
            .await?
        }
        "job" => {
            c.call(Call::Enqueue {
                queue: target,
                json,
                delay_secs: None,
            })
            .await?
        }
        "call" => c.call(serde_json::from_str::<Call>(&json)?).await?,
        other => anyhow::bail!("{other}? {usage}"),
    };
    println!("{reply:?}");
    Ok(())
}
