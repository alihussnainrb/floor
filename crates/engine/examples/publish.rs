//! Publishes MQTT messages or enqueues a job through floord's engine, as a backend would: for
//! end-to-end checks of other backends.
//!
//! ```text
//! FLOOR_LINK=… FLOOR_LINK_TOKEN=… cargo run -p floor-engine --example publish -- mqtt dev-1/events '{"…"}'
//! FLOOR_LINK=… FLOOR_LINK_TOKEN=… cargo run -p floor-engine --example publish -- job receipts '{"visit":1}'
//! ```

use floor_link::{Call, Client, Hello, VERSION};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, target, json] = args.as_slice() else {
        anyhow::bail!("usage: publish mqtt <topic> <json> | publish job <queue> <json>");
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
                topic: target.clone(),
                payload: json.clone().into_bytes(),
                retain: false,
            })
            .await?
        }
        "job" => {
            c.call(Call::Enqueue {
                queue: target.clone(),
                json: json.clone(),
                delay_secs: None,
            })
            .await?
        }
        other => anyhow::bail!("{other}? mqtt or job"),
    };
    println!("{reply:?}");
    Ok(())
}
