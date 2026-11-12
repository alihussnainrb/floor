//! `floor devices` and `floor claim-codes`, plus `floor devices simulate`: a stand-in device that
//! runs the real protocol (key, claim, approval, token, MQTT) for testing and as a reference
//! for firmware.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use clap::Subcommand;
use floor_api::{
    ClaimCode, CreateClaimCodes, CreatedClaimCodes, Device, DeviceClaim, DeviceClaimResponse,
    DeviceStatus, DeviceToken, DeviceTokenRequest,
};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use reqwest::Method;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeReasonCode};
use serde_json::json;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum DevicesCmd {
    List {
        #[arg(long)]
        project: Option<String>,
        /// pending, active or revoked.
        #[arg(long)]
        status: Option<String>,
    },
    /// Show a device (ID or project/HARDWARE-ID).
    Show { device: String },
    /// Approve a pending device.
    Approve { device: String },
    /// Reject a pending device or revoke an active one.
    Revoke { device: String },
    Delete {
        device: String,
        #[arg(long)]
        yes: bool,
    },
    /// Act as a device: create a key, claim, wait for approval, get a token, connect to MQTT.
    Simulate {
        project: String,
        #[arg(long, default_value = "SIM-0001")]
        hardware_id: String,
        #[arg(long)]
        claim_code: Option<String>,
        /// MQTT broker host:port.
        #[arg(long, default_value = "127.0.0.1:1883")]
        mqtt: String,
        /// Seconds to wait for an operator to approve.
        #[arg(long, default_value_t = 300)]
        wait: u64,
        /// Print the device token as JSON and stop (skip the MQTT check).
        #[arg(long)]
        token_only: bool,
        /// After the checks, stay connected this many seconds publishing health and telemetry
        /// (0 = disconnect straight away).
        #[arg(long, default_value_t = 0)]
        stay: u64,
        /// Seconds between health reports while staying.
        #[arg(long, default_value_t = 10)]
        health_every: u64,
    },
}

#[derive(Subcommand)]
pub enum CodesCmd {
    List {
        project: String,
    },
    /// Make claim codes to print on device labels (shown once).
    Create {
        project: String,
        #[arg(long, default_value_t = 1)]
        count: u32,
        #[arg(long, default_value = "")]
        label: String,
        /// Devices presenting the code are approved without review.
        #[arg(long)]
        auto_approve: bool,
        #[arg(long)]
        expires_in_days: Option<u32>,
    },
    Delete {
        project: String,
        id: String,
    },
}

fn status_label(s: DeviceStatus) -> &'static str {
    match s {
        DeviceStatus::Pending => "pending",
        DeviceStatus::Active => "active",
        DeviceStatus::Revoked => "revoked",
    }
}

async fn resolve(client: &Client, device: &str) -> anyhow::Result<Device> {
    if let Ok(id) = device.parse::<uuid::Uuid>() {
        return client.get(&format!("/v1/devices/{id}")).await;
    }
    let (project, hw) = device
        .split_once('/')
        .context("give a device ID or project/HARDWARE-ID")?;
    let list: Vec<Device> = client
        .get(&format!("/v1/devices?project={project}"))
        .await?;
    list.into_iter()
        .find(|d| d.hardware_id == hw)
        .with_context(|| format!("no device {hw} in {project}"))
}

fn show(d: &Device, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(d);
    }
    println!(
        "{}/{} ({})",
        d.project,
        d.hardware_id,
        status_label(d.status)
    );
    println!("  id:          {}", d.id);
    println!(
        "  type:        {}",
        if d.kind.is_empty() { "-" } else { &d.kind }
    );
    println!("  fingerprint: {}", d.key_fingerprint);
    println!("  topics:      {}", d.mqtt_topics);
    println!(
        "  firmware:    {}",
        d.firmware_version.as_deref().unwrap_or("-")
    );
    println!("  tokens:      {}", d.token_count);
    Ok(())
}

pub async fn devices(
    client: &Client,
    endpoint: &str,
    cmd: DevicesCmd,
    json: bool,
) -> anyhow::Result<()> {
    match cmd {
        DevicesCmd::List { project, status } => {
            let mut q = Vec::new();
            if let Some(p) = &project {
                q.push(format!("project={p}"));
            }
            if let Some(s) = &status {
                q.push(format!("status={s}"));
            }
            let list: Vec<Device> = client.get(&format!("/v1/devices?{}", q.join("&"))).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|d| {
                    [
                        format!("{}/{}", d.project, d.hardware_id),
                        status_label(d.status).into(),
                        d.kind.clone(),
                        d.firmware_version.clone().unwrap_or_default(),
                        d.key_fingerprint[..14].to_owned() + "…",
                    ]
                })
                .collect();
            print_table(["DEVICE", "STATUS", "TYPE", "FIRMWARE", "KEY"], &rows);
        }
        DevicesCmd::Show { device } => show(&resolve(client, &device).await?, json)?,
        DevicesCmd::Approve { device } => {
            let d = resolve(client, &device).await?;
            let d: Device = client
                .post_empty(&format!("/v1/devices/{}/approve", d.id))
                .await?;
            show(&d, json)?;
        }
        DevicesCmd::Revoke { device } => {
            let d = resolve(client, &device).await?;
            let d: Device = client
                .post_empty(&format!("/v1/devices/{}/revoke", d.id))
                .await?;
            show(&d, json)?;
        }
        DevicesCmd::Delete { device, yes } => {
            if !yes {
                bail!("deleting a device can't be undone; re-run with --yes");
            }
            let d = resolve(client, &device).await?;
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/devices/{}", d.id), None)
                .await?;
            println!("Deleted {}/{}", d.project, d.hardware_id);
        }
        DevicesCmd::Simulate {
            project,
            hardware_id,
            claim_code,
            mqtt,
            wait,
            token_only,
            stay,
            health_every,
        } => {
            simulate(
                endpoint,
                &project,
                &hardware_id,
                claim_code,
                &mqtt,
                wait,
                token_only,
                stay,
                health_every,
            )
            .await?
        }
    }
    Ok(())
}

pub async fn codes(client: &Client, cmd: CodesCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        CodesCmd::List { project } => {
            let list: Vec<ClaimCode> = client
                .get(&format!("/v1/projects/{project}/claim-codes"))
                .await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 4]> = list
                .iter()
                .map(|c| {
                    [
                        c.hint.clone(),
                        c.label.clone(),
                        format!(
                            "{}/{}",
                            c.uses,
                            c.max_uses.map_or("∞".into(), |m| m.to_string())
                        ),
                        if c.auto_approve {
                            "auto-approve"
                        } else {
                            "review"
                        }
                        .into(),
                    ]
                })
                .collect();
            print_table(["CODE", "LABEL", "USES", "APPROVAL"], &rows);
        }
        CodesCmd::Create {
            project,
            count,
            label,
            auto_approve,
            expires_in_days,
        } => {
            let created: CreatedClaimCodes = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/claim-codes"),
                    &CreateClaimCodes {
                        count,
                        label,
                        auto_approve,
                        max_uses: None,
                        expires_in_days,
                    },
                )
                .await?;
            if json {
                return print_json(&created);
            }
            println!("Claim codes for {project} (shown once; print them on the labels):");
            for c in &created.codes {
                println!("  {c}");
            }
        }
        CodesCmd::Delete { project, id } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/claim-codes/{id}"),
                    None,
                )
                .await?;
            println!("Deleted claim code");
        }
    }
    Ok(())
}

// --- simulator -------------------------------------------------------------------------------

fn b64(b: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(b)
}

fn key_path(project: &str, hw: &str) -> anyhow::Result<PathBuf> {
    let dir = dirs::config_dir()
        .context("no config directory")?
        .join("floor")
        .join("simulated-devices");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{project}-{hw}.key")))
}

/// The device's private key, kept between runs like a real device would.
fn load_or_create_key(project: &str, hw: &str) -> anyhow::Result<SigningKey> {
    let path = key_path(project, hw)?;
    if let Ok(hex) = std::fs::read_to_string(&path) {
        let bytes: Vec<u8> = (0..hex.trim().len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex.trim()[i..i + 2], 16))
            .collect::<Result<_, _>>()?;
        return Ok(SigningKey::from_slice(&bytes)?);
    }
    let key = loop {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("os rng: {e}"))?;
        if let Ok(k) = SigningKey::from_slice(&bytes) {
            break k;
        }
    };
    let hex: String = key.to_bytes().iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&path, hex)?;
    println!("  generated a new device key ({})", path.display());
    Ok(key)
}

fn assertion(key: &SigningKey, iss: &str, aud: &str) -> String {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let header = b64(br#"{"alg":"ES256","typ":"JWT"}"#);
    let claims = json!({ "iss": iss, "aud": aud, "iat": now, "exp": now + 120 });
    let input = format!("{header}.{}", b64(claims.to_string().as_bytes()));
    let sig: Signature = key.sign(input.as_bytes());
    format!("{input}.{}", b64(&sig.to_bytes()))
}

#[allow(clippy::too_many_arguments)]
async fn simulate(
    endpoint: &str,
    project: &str,
    hw: &str,
    claim_code: Option<String>,
    mqtt: &str,
    wait: u64,
    token_only: bool,
    stay: u64,
    health_every: u64,
) -> anyhow::Result<()> {
    let anon = Client::new(endpoint, None)?;
    // With --token-only, progress goes to stderr so stdout is just the JSON.
    macro_rules! println {
        ($($t:tt)*) => {
            if token_only { eprintln!($($t)*) } else { std::println!($($t)*) }
        };
    }
    println!("1. Device key");
    let key = load_or_create_key(project, hw)?;
    let point = key.verifying_key().to_sec1_point(false);
    let p = point.as_bytes();

    println!("2. Claim {project}/{hw}");
    let claimed: DeviceClaimResponse = anon
        .call(
            Method::POST,
            "/v1/devices/claim",
            &DeviceClaim {
                project: project.into(),
                hardware_id: hw.into(),
                public_key: json!({ "kty": "EC", "crv": "P-256", "x": b64(&p[1..33]), "y": b64(&p[33..65]) }),
                claim_code,
                kind: Some("Simulator".into()),
                firmware_version: Some(format!("floor-cli {}", env!("CARGO_PKG_VERSION"))),
            },
        )
        .await?;
    println!(
        "  status {}, key {}",
        status_label(claimed.status),
        &claimed.key_fingerprint[..23]
    );

    println!("3. Device token");
    let iss = format!("{project}/{hw}");
    let aud = format!("{}/v1/devices/token", endpoint.trim_end_matches('/'));
    let deadline = std::time::Instant::now() + Duration::from_secs(wait);
    let mut announced = false;
    let token: DeviceToken = loop {
        let req = DeviceTokenRequest {
            assertion: assertion(&key, &iss, &aud),
            firmware_version: None,
        };
        match anon.call(Method::POST, "/v1/devices/token", &req).await {
            Ok(t) => break t,
            Err(e)
                if e.to_string().contains("waiting for approval")
                    && std::time::Instant::now() < deadline =>
            {
                if !announced {
                    println!(
                        "  waiting for approval: approve {iss} in the console (Devices) or run"
                    );
                    println!("    floor devices approve {iss}");
                    announced = true;
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            Err(e) => return Err(e),
        }
    };
    println!(
        "  got a token for {} (expires in {} s)",
        token.mqtt_username, token.expires_in
    );
    if token_only {
        std::println!("{}", serde_json::to_string_pretty(&token)?);
        return Ok(());
    }

    println!("4. MQTT {mqtt} as {}", token.mqtt_username);
    let (host, port) = mqtt.rsplit_once(':').context("--mqtt must be host:port")?;
    let mut opts = MqttOptions::new(token.mqtt_username.clone(), host, port.parse()?);
    opts.set_credentials(token.mqtt_username.clone(), token.access_token.clone());
    opts.set_keep_alive(Duration::from_secs(30));
    let (client, mut events) = AsyncClient::new(opts, 10);

    let own = format!("{project}/{hw}/cmd");
    let foreign = format!("{project}/SOMEONE-ELSE/#");
    let status_topic = format!("{project}/{hw}/status");
    let mut connected = false;
    let mut acks = 0;
    let timeout = tokio::time::sleep(Duration::from_secs(10));
    tokio::pin!(timeout);
    loop {
        tokio::select! {
            () = &mut timeout => bail!("timed out talking to the broker"),
            ev = events.poll() => match ev {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    connected = true;
                    println!("  connected (token accepted)");
                    client.subscribe(&own, QoS::AtLeastOnce).await?;
                    client.subscribe(&foreign, QoS::AtLeastOnce).await?;
                    client.publish(&status_topic, QoS::AtLeastOnce, true, "online").await?;
                }
                Ok(Event::Incoming(Packet::SubAck(ack))) => {
                    let ok = matches!(ack.return_codes.first(), Some(SubscribeReasonCode::Success(_)));
                    let topic = if acks == 0 { &own } else { &foreign };
                    println!("  subscribe {topic}: {}", if ok { "allowed" } else { "denied" });
                    acks += 1;
                }
                Ok(Event::Incoming(Packet::PubAck(_))) => {
                    println!("  publish {status_topic}: delivered");
                    acks += 1;
                }
                Ok(_) => {}
                Err(e) if !connected => bail!("broker refused the connection: {e}"),
                Err(e) => bail!("connection lost: {e}"),
            }
        }
        if acks >= 3 {
            break;
        }
    }
    if stay > 0 {
        println!(
            "5. Staying connected {stay} s: health every {health_every} s on {project}/{hw}/health"
        );
        let health_topic = format!("{project}/{hw}/health");
        let telemetry_topic = format!("{project}/{hw}/telemetry");
        let started = std::time::Instant::now();
        let deadline = tokio::time::sleep(Duration::from_secs(stay));
        tokio::pin!(deadline);
        let mut tick = tokio::time::interval(Duration::from_secs(health_every.max(1)));
        let mut n: u64 = 0;
        loop {
            tokio::select! {
                () = &mut deadline => break,
                _ = tick.tick() => {
                    n += 1;
                    let health = json!({
                        "rssi_dbm": -60 - (n % 15) as i64,
                        "uptime_s": started.elapsed().as_secs(),
                        "free_heap_kb": 140 + (n % 7),
                        "temp_c": 38 + (n % 5),
                        "firmware": "sim-1.0.0",
                    });
                    client.publish(&health_topic, QoS::AtMostOnce, false, health.to_string()).await?;
                    let telemetry = json!({ "lux": 20 + (n * 7) % 80, "lamps_on": n % 9 });
                    client.publish(&telemetry_topic, QoS::AtMostOnce, false, telemetry.to_string()).await?;
                }
                ev = events.poll() => if let Err(e) = ev {
                    bail!("connection lost: {e}");
                },
            }
        }
    }
    client.disconnect().await.ok();
    // Let the DISCONNECT reach the broker before the process exits.
    let _ = tokio::time::timeout(Duration::from_millis(500), events.poll()).await;
    println!(
        "Done: the device can use only {} on the broker.",
        token.mqtt_topics
    );
    Ok(())
}
