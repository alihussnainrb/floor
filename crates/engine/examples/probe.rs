//! An end-to-end check of the engine in a running floord: a tiny backend that publishes over
//! MQTT through floord and expects the message back as a trigger (through the real broker),
//! waits for a tick, and tries KV, realtime, a device command and a secret.
//!
//! ```text
//! FLOOR_LINK=127.0.0.1:7811 FLOOR_LINK_TOKEN=fl1_… cargo run -p floor-engine --example probe
//! ```

use std::time::{Duration, Instant};

use floor::link::{Call, Client, Hello, Incoming, Reply, Trigger, TriggerSpec, VERSION};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let link = std::env::var("FLOOR_LINK")?;
    let token = std::env::var("FLOOR_LINK_TOKEN")?;
    let hello = Hello {
        version: VERSION,
        token,
        triggers: vec![
            TriggerSpec::Mqtt {
                filter: "+/probe".into(),
            },
            TriggerSpec::Every {
                name: "probe-tick".into(),
                millis: 200,
            },
        ],
        name: "engine probe".into(),
        pid: std::process::id(),
    };
    let (c, mut rx) = Client::connect(&link, hello).await?;
    let project = c.welcome.project.clone();
    println!("welcomed into {project}");
    c.ready().await?;

    // MQTT through the real broker and back, 200 times, one at a time.
    let mut lat = Vec::new();
    let mut ticks = 0;
    for i in 0..200 {
        let t = Instant::now();
        c.call(Call::MqttPublish {
            topic: format!("dev-{}/probe", i % 4),
            payload: format!("m{i}").into_bytes(),
            retain: false,
        })
        .await?;
        loop {
            match tokio::time::timeout(Duration::from_secs(2), rx.recv()).await? {
                Some(Incoming::Trigger {
                    id,
                    trigger: Trigger::Mqtt { topic, payload, .. },
                }) => {
                    c.ack(id, Ok(())).await?;
                    if payload == format!("m{i}").as_bytes() {
                        assert_eq!(topic, format!("{project}/dev-{}/probe", i % 4));
                        lat.push(t.elapsed());
                        break;
                    }
                }
                Some(Incoming::Trigger {
                    id,
                    trigger: Trigger::Tick { .. },
                }) => {
                    ticks += 1;
                    c.ack(id, Ok(())).await?;
                }
                other => anyhow::bail!("unexpected {other:?}"),
            }
        }
    }
    lat.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "mqtt publish → broker → trigger: 200 round trips, p50 {:.3} ms, p99 {:.3} ms",
        ms(lat[100]),
        ms(lat[197])
    );

    // A tick (some may have come already).
    let start = Instant::now();
    while ticks == 0 && start.elapsed() < Duration::from_secs(2) {
        if let Ok(Some(Incoming::Trigger {
            id,
            trigger: Trigger::Tick { name },
        })) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await
        {
            assert_eq!(name, "probe-tick");
            ticks += 1;
            c.ack(id, Ok(())).await?;
        }
    }
    println!("ticks: {ticks}");
    anyhow::ensure!(ticks > 0, "no tick arrived");

    c.call(Call::KvSet {
        key: "probe:k".into(),
        value: b"v1".to_vec(),
        ttl_secs: Some(60),
    })
    .await?;
    let v = c
        .call(Call::KvGet {
            key: "probe:k".into(),
        })
        .await?;
    anyhow::ensure!(v == Reply::Value(Some(b"v1".to_vec())), "kv: {v:?}");
    c.call(Call::KvDelete {
        key: "probe:k".into(),
    })
    .await?;
    println!("kv: set, got and deleted");

    let r = c
        .call(Call::RealtimePublish {
            channel: "app:probe".into(),
            json: r#"{"hello":1}"#.into(),
        })
        .await?;
    println!("realtime publish: {r:?}");

    let e = c
        .call(Call::DeviceCommand {
            device: "no-such-device".into(),
            name: "reboot".into(),
            args: "{}".into(),
            timeout_secs: None,
        })
        .await;
    println!(
        "device command to a missing device: {}",
        match e {
            Err(e) => e.to_string(),
            Ok(r) => format!("{r:?}"),
        }
    );

    let s = c
        .call(Call::Secret {
            name: "PROBE_MISSING".into(),
        })
        .await?;
    println!("missing secret: {s:?}");

    let bad = c
        .call(Call::RealtimePublish {
            channel: "devices".into(),
            json: "{}".into(),
        })
        .await;
    anyhow::ensure!(bad.is_err(), "publishing on devices should be refused");
    println!("publishing outside app: refused");
    println!("ok");
    Ok(())
}
