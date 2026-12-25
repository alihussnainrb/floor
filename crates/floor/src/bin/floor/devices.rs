//! `floor devices` and `floor claim-codes`, plus `floor devices simulate`: a stand-in device that
//! runs the real protocol (key, claim, approval, token, MQTT) for testing and as a reference
//! for firmware.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use clap::Subcommand;
use floor::api::{
    ClaimCode, Command, CommandStatus, CreateClaimCodes, CreatedClaimCodes, Device, DeviceClaim,
    DeviceClaimResponse, DeviceConfig, DevicePage, DeviceStatus, DeviceToken, DeviceTokenRequest,
    PatchConfig, SendCommand,
};
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use reqwest::Method;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, SubscribeReasonCode};
use serde_json::json;

use crate::client::{Client, OfProject};
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum DevicesCmd {
    /// The project's devices, with state, firmware and when each was last seen.
    List {
        #[command(flatten)]
        project: OfProject,
        #[command(flatten)]
        filter: DeviceFilter,
    },
    /// Show a device (ID or project/HARDWARE-ID).
    Show { device: String },
    /// Show the device's desired and reported config, or change desired settings.
    Config {
        device: String,
        /// `key=value`; the value is read as JSON when it parses (60, true, "x", {...}).
        #[arg(long = "set")]
        set: Vec<String>,
        #[arg(long = "remove")]
        remove: Vec<String>,
    },
    /// Send a command and wait for the device's answer.
    Command {
        device: String,
        name: String,
        /// JSON arguments.
        #[arg(long, default_value = "{}")]
        args: String,
        #[arg(long, default_value_t = 30)]
        timeout: u32,
        /// Don't wait for the answer.
        #[arg(long)]
        no_wait: bool,
    },
    /// Recent commands and their answers.
    Commands { device: String },
    /// Approve a pending device.
    Approve { device: String },
    /// Reject a pending device or revoke an active one.
    Revoke { device: String },
    /// Forget a device and its history. It can claim again.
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
        /// Act as a camera: push a test pattern with this ffmpeg for each stream the desired
        /// config's `media.push` lists, and stop when it's removed.
        #[arg(long, value_name = "FFMPEG")]
        camera: Option<String>,
        /// MediaMTX's RTSP listener for --camera.
        #[arg(long, default_value = "rtsp://127.0.0.1:8554")]
        rtsp: String,
        /// Take release offers: download, check the SHA-256, "install", report on ota/status.
        #[arg(long)]
        ota: bool,
        /// With --ota: report every install as failed (to try automatic pauses).
        #[arg(long)]
        ota_fail: bool,
        /// The device type it claims as (releases target it), e.g. gate-controller.
        #[arg(long, default_value = "Simulator")]
        kind: String,
        /// While staying, answer Floor Connect with a real shell and commands on this machine
        /// (`floor connect <project>/<device>`). Only for trying Connect on your own computer.
        #[arg(long)]
        allow_shell: bool,
        /// The firmware version it claims with.
        #[arg(long)]
        firmware: Option<String>,
    },
}

/// Which devices `floor devices list` shows.
#[derive(clap::Args, Default)]
pub struct DeviceFilter {
    /// pending, active or revoked.
    #[arg(long)]
    status: Option<String>,
    /// Only approved devices that are connected now.
    #[arg(long, conflicts_with = "offline")]
    online: bool,
    /// Only approved devices that aren't connected.
    #[arg(long)]
    offline: bool,
    /// Part of the hardware id, name, type, firmware version or a label, such as the site.
    #[arg(long)]
    search: Option<String>,
    /// Only one organization's devices, by its slug or id.
    #[arg(long)]
    org: Option<String>,
    /// Only devices of this type.
    #[arg(long = "type")]
    kind: Option<String>,
    /// Only devices running this firmware version.
    #[arg(long)]
    firmware: Option<String>,
    /// Stop after this many; without it, every match.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    limit: Option<u32>,
}

/// The most devices Floor gives at a time.
const PAGE: usize = 500;

impl DeviceFilter {
    /// The filters as a query string's pairs.
    fn pairs(&self) -> Vec<(&'static str, &str)> {
        let online = match (self.online, self.offline) {
            (true, _) => Some("true"),
            (_, true) => Some("false"),
            _ => None,
        };
        [
            ("status", self.status.as_deref()),
            ("online", online),
            ("search", self.search.as_deref()),
            ("org", self.org.as_deref()),
            ("kind", self.kind.as_deref()),
            ("firmware", self.firmware.as_deref()),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.map(|v| (name, v)))
        .collect()
    }
}

/// A page of devices, or the whole list, which a floord from before pages answers.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Listed {
    Page(DevicePage),
    All(Vec<Device>),
}

/// The devices at `path` that `filter` keeps, `most` at most, read page by page. With `may_miss`,
/// None where this token may not look or the project hasn't got the organization.
async fn read_list(
    client: &Client,
    path: &str,
    filter: &DeviceFilter,
    most: usize,
    may_miss: bool,
) -> anyhow::Result<Option<Vec<Device>>> {
    let base = reqwest::Url::parse("http://floor").expect("a URL");
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    while all.len() < most {
        let mut query = filter.pairs();
        let limit = (most - all.len()).min(PAGE).to_string();
        query.push(("limit", &limit));
        if let Some(c) = &cursor {
            query.push(("cursor", c));
        }
        let mut url = base.join(path)?;
        url.query_pairs_mut().extend_pairs(query);
        let at = format!("{}?{}", url.path(), url.query().unwrap_or_default());
        let listed = if may_miss {
            match client.wide(&at).await? {
                Some(listed) => listed,
                None => return Ok(None),
            }
        } else {
            client.get(&at).await?
        };
        match listed {
            Listed::Page(page) => {
                all.extend(page.devices);
                cursor = page.next;
                if cursor.is_none() {
                    break;
                }
            }
            Listed::All(list) => {
                // It took no notice of a filter it doesn't know: the list would be wrong.
                if filter.pairs().iter().any(|(name, _)| *name != "status") {
                    bail!(
                        "this Floor is older than these filters: only --status works until it's updated"
                    );
                }
                all = list;
                all.truncate(most);
                break;
            }
        }
    }
    Ok(Some(all))
}

/// The devices of `project`; without one, of every project this token reaches.
async fn list_devices(
    client: &Client,
    project: Option<&str>,
    filter: &DeviceFilter,
) -> anyhow::Result<Vec<Device>> {
    let most = filter.limit.map_or(usize::MAX, |l| l as usize);
    let of = |slug: &str| format!("/v1/projects/{slug}/devices");
    if let Some(slug) = project {
        let theirs = read_list(client, &of(slug), filter, most, false).await?;
        return Ok(theirs.unwrap_or_default());
    }
    if let Some(all) = read_list(client, "/v1/admin/devices", filter, most, true).await? {
        return Ok(all);
    }
    let mut all = Vec::new();
    for p in client.list_projects().await? {
        let theirs = read_list(client, &of(&p.slug), filter, most - all.len(), true).await?;
        all.extend(theirs.unwrap_or_default());
    }
    Ok(all)
}

#[derive(Subcommand)]
pub enum CodesCmd {
    /// The project's claim codes, and which device used each.
    List { project: String },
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
    /// Delete a claim code: devices can't claim with it any more.
    Delete { project: String, id: String },
}

fn status_label(s: DeviceStatus) -> &'static str {
    match s {
        DeviceStatus::Pending => "pending",
        DeviceStatus::Active => "active",
        DeviceStatus::Revoked => "revoked",
    }
}

fn describe_command(c: &Command) -> String {
    let took = c
        .answered_at
        .map(|a| {
            let secs = (a - c.sent_at).as_seconds_f64();
            if secs < 1.0 {
                format!("{} ms", (secs * 1000.0).round())
            } else {
                format!("{secs:.1} s")
            }
        })
        .unwrap_or_default();
    match c.status {
        CommandStatus::Sent => "sent · waiting for ack".into(),
        CommandStatus::Acked => format!(
            "acked in {took}{}",
            c.result
                .as_ref()
                .map(|r| format!(" · {r}"))
                .unwrap_or_default()
        ),
        CommandStatus::Failed => format!("failed: {}", c.error.clone().unwrap_or_default()),
        CommandStatus::TimedOut => format!("timed out after {} s", c.timeout_secs),
    }
}

async fn resolve(client: &Client, device: &str) -> anyhow::Result<Device> {
    if let Ok(id) = device.parse::<uuid::Uuid>() {
        return Ok(client.find(&format!("devices/{id}")).await?.1);
    }
    let (project, hw) = device
        .split_once('/')
        .context("give a device ID or project/HARDWARE-ID")?;
    let one = client
        .floor()
        .get(&format!("/v1/projects/{project}/devices/{hw}"))
        .await;
    match one {
        // A floord from before 0.1.3 takes only the device's id here: look it up in the list.
        Err(e) if e.status() == Some(reqwest::StatusCode::BAD_REQUEST) => {}
        one => return one.map_err(crate::client::cli_error),
    }
    let list: Vec<Device> = client
        .get(&format!("/v1/projects/{project}/devices"))
        .await?;
    list.into_iter()
        .find(|d| d.hardware_id == hw)
        .with_context(|| format!("no device {hw} in {project}"))
}

/// `active · online`: whether it's let in, and for one that is, whether it's connected.
fn presence_label(d: &Device) -> String {
    match (d.status, d.online) {
        (DeviceStatus::Active, true) => "active · online".into(),
        (DeviceStatus::Active, false) => "active · offline".into(),
        (s, _) => status_label(s).into(),
    }
}

/// A device's own route, which its project's team may use too.
fn route(d: &Device) -> String {
    format!("/v1/projects/{}/devices/{}", d.project, d.id)
}

fn show(d: &Device, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(d);
    }
    let when = |t: Option<time::OffsetDateTime>| {
        t.and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_else(|| "never".into())
    };
    println!("{}/{} ({})", d.project, d.hardware_id, presence_label(d));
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
    println!("  org:         {}", d.org.as_deref().unwrap_or("-"));
    println!("  last seen:   {}", when(d.last_seen_at));
    if let Some(h) = &d.health {
        println!("  health:      {h} at {}", when(d.health_at));
    }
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
        DevicesCmd::List { project, filter } => {
            let list = list_devices(client, project.slug(), &filter).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|d| {
                    [
                        format!("{}/{}", d.project, d.hardware_id),
                        presence_label(d),
                        d.org.clone().unwrap_or_default(),
                        d.kind.clone(),
                        d.firmware_version.clone().unwrap_or_default(),
                        d.key_fingerprint[..14].to_owned() + "…",
                    ]
                })
                .collect();
            print_table(
                ["DEVICE", "STATUS", "ORG", "TYPE", "FIRMWARE", "KEY"],
                &rows,
            );
        }
        DevicesCmd::Show { device } => show(&resolve(client, &device).await?, json)?,
        DevicesCmd::Config {
            device,
            set,
            remove,
        } => {
            let d = resolve(client, &device).await?;
            let path = format!(
                "/v1/projects/{}/devices/{}/config",
                d.project, d.hardware_id
            );
            let c: DeviceConfig = if set.is_empty() && remove.is_empty() {
                client.get(&path).await?
            } else {
                let mut patch = PatchConfig {
                    remove,
                    ..PatchConfig::default()
                };
                for kv in set {
                    let (k, v) = kv
                        .split_once('=')
                        .with_context(|| format!("{kv:?} is not key=value"))?;
                    let value = serde_json::from_str(v)
                        .unwrap_or_else(|_| serde_json::Value::String(v.to_owned()));
                    patch.set.insert(k.to_owned(), value);
                }
                client.call(Method::PATCH, &path, &patch).await?
            };
            if json {
                return print_json(&c);
            }
            println!(
                "Config v{} of {}/{}{}",
                c.version,
                d.project,
                d.hardware_id,
                if c.pending_since.is_some() {
                    " · changes pending"
                } else {
                    ""
                }
            );
            let rows: Vec<[String; 4]> = c
                .settings
                .iter()
                .map(|s| {
                    let show = |v: &Option<serde_json::Value>| {
                        v.as_ref().map_or("—".to_owned(), ToString::to_string)
                    };
                    [
                        s.key.clone(),
                        show(&s.desired),
                        show(&s.reported),
                        if s.in_sync {
                            "in sync".into()
                        } else {
                            "PENDING".into()
                        },
                    ]
                })
                .collect();
            print_table(["SETTING", "DESIRED", "REPORTED", "STATE"], &rows);
        }
        DevicesCmd::Command {
            device,
            name,
            args,
            timeout,
            no_wait,
        } => {
            let d = resolve(client, &device).await?;
            let base = format!(
                "/v1/projects/{}/devices/{}/commands",
                d.project, d.hardware_id
            );
            let args: serde_json::Value =
                serde_json::from_str(&args).context("--args must be JSON")?;
            let sent: Command = client
                .call(
                    Method::POST,
                    &base,
                    &SendCommand {
                        name,
                        args,
                        timeout_secs: Some(timeout),
                    },
                )
                .await?;
            if no_wait {
                if json {
                    return print_json(&sent);
                }
                println!("Sent {}", sent.id);
                return Ok(());
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(u64::from(timeout) + 10);
            let done = loop {
                let list: Vec<Command> = client.get(&format!("{base}?limit=50")).await?;
                if let Some(c) = list
                    .into_iter()
                    .find(|c| c.id == sent.id && c.status != CommandStatus::Sent)
                {
                    break c;
                }
                if std::time::Instant::now() > deadline {
                    bail!("no answer recorded for {}", sent.id);
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            };
            if json {
                return print_json(&done);
            }
            println!("{}", describe_command(&done));
        }
        DevicesCmd::Commands { device } => {
            let d = resolve(client, &device).await?;
            let list: Vec<Command> = client
                .get(&format!(
                    "/v1/projects/{}/devices/{}/commands",
                    d.project, d.hardware_id
                ))
                .await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 4]> = list
                .iter()
                .map(|c| {
                    [
                        format!("{} {}", c.name, c.args),
                        c.sent_by.clone(),
                        c.sent_at
                            .format(&time::format_description::well_known::Rfc3339)
                            .unwrap_or_default(),
                        describe_command(c),
                    ]
                })
                .collect();
            print_table(["COMMAND", "BY", "SENT", "STATUS"], &rows);
        }
        DevicesCmd::Approve { device } => {
            let d = resolve(client, &device).await?;
            let d: Device = client.post_empty(&format!("{}/approve", route(&d))).await?;
            show(&d, json)?;
        }
        DevicesCmd::Revoke { device } => {
            let d = resolve(client, &device).await?;
            let d: Device = client.post_empty(&format!("{}/revoke", route(&d))).await?;
            show(&d, json)?;
        }
        DevicesCmd::Delete { device, yes } => {
            if !yes {
                bail!("deleting a device can't be undone; re-run with --yes");
            }
            let d = resolve(client, &device).await?;
            client
                .no_content::<()>(Method::DELETE, &route(&d), None)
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
            camera,
            rtsp,
            ota,
            ota_fail,
            kind,
            firmware,
            allow_shell,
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
                camera.map(|ffmpeg| (ffmpeg, rtsp)),
                ota.then_some(ota_fail),
                (kind, firmware),
                allow_shell,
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
                        group_id: None,
                        org: None,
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
    // Progress, not output: `simulate --token-only` keeps stdout for the token's JSON.
    eprintln!("  generated a new device key ({})", path.display());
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
    camera: Option<(String, String)>,
    ota: Option<bool>,
    (kind, firmware): (String, Option<String>),
    allow_shell: bool,
) -> anyhow::Result<()> {
    let anon = Client::new(endpoint, None)?;
    let mut pushing: std::collections::BTreeMap<String, tokio::process::Child> = Default::default();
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
                kind: Some(kind.clone()),
                firmware_version: Some(
                    firmware
                        .clone()
                        .unwrap_or_else(|| format!("floor-cli {}", env!("CARGO_PKG_VERSION"))),
                ),
                certificate_chain: None,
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
            "5. Staying connected {stay} s: health every {health_every} s, following config and commands"
        );
        let health_topic = format!("{project}/{hw}/health");
        let telemetry_topic = format!("{project}/{hw}/telemetry");
        let config_topic = format!("{project}/{hw}/config");
        let state_topic = format!("{project}/{hw}/state");
        let ack_topic = format!("{project}/{hw}/cmd/ack");
        // `own` (…/cmd) is already subscribed; the desired config arrives retained on subscribe.
        client.subscribe(&config_topic, QoS::AtLeastOnce).await?;
        let ota_topic = format!("{project}/{hw}/ota");
        let ota_status = format!("{project}/{hw}/ota/status");
        if ota.is_some() {
            client.subscribe(&ota_topic, QoS::AtLeastOnce).await?;
        }
        let ring_topic = format!("{project}/{hw}/connect/ring");
        if allow_shell {
            client.subscribe(&ring_topic, QoS::AtLeastOnce).await?;
            println!(
                "  answering Floor Connect rings with {}",
                crate::connect::default_shell()
            );
        }
        let mut installing: Option<String> = None;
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
                ev = events.poll() => match ev {
                    Ok(Event::Incoming(Packet::Publish(p))) if p.topic == config_topic => {
                        // Apply the desired config and report what now runs.
                        let desired: serde_json::Value = serde_json::from_slice(&p.payload).unwrap_or_default();
                        println!("  config v{} received: {}", desired["version"], desired["config"]);
                        if let Some((ffmpeg, rtsp)) = &camera {
                            let want: std::collections::BTreeSet<String> = desired["config"]["media.push"]
                                .as_array()
                                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                                .unwrap_or_default();
                            let stop: Vec<String> = pushing.keys().filter(|s| !want.contains(*s)).cloned().collect();
                            for s in stop {
                                if let Some(mut child) = pushing.remove(&s) {
                                    child.kill().await.ok();
                                    println!("  camera {s}: stopped pushing");
                                }
                            }
                            for s in want {
                                if pushing.contains_key(&s) {
                                    continue;
                                }
                                let base = rtsp.trim_end_matches('/');
                                let (scheme, rest) = base.split_once("://").unwrap_or(("rtsp", base));
                                let url = format!("{scheme}://{rest}/{project}/{hw}/{s}?jwt={}", token.access_token);
                                let child = tokio::process::Command::new(ffmpeg)
                                    .args([
                                        "-hide_banner", "-loglevel", "error", "-re", "-f", "lavfi",
                                        "-i", "testsrc=size=640x360:rate=15", "-c:v", "libx264",
                                        "-preset", "ultrafast", "-tune", "zerolatency", "-g", "30",
                                        "-b:v", "600k", "-pix_fmt", "yuv420p", "-f", "rtsp",
                                        "-rtsp_transport", "tcp", &url,
                                    ])
                                    .stdin(std::process::Stdio::null())
                                    .kill_on_drop(true)
                                    .spawn();
                                match child {
                                    Ok(c) => {
                                        println!("  camera {s}: pushing to {project}/{hw}/{s}");
                                        pushing.insert(s, c);
                                    }
                                    Err(e) => println!("  camera {s}: can't start {ffmpeg}: {e}"),
                                }
                            }
                        }
                        client.publish(&state_topic, QoS::AtLeastOnce, true, desired.to_string()).await?;
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) if allow_shell && p.topic == ring_topic => {
                        let ring: serde_json::Value = serde_json::from_slice(&p.payload).unwrap_or_default();
                        println!("  connect: session {} rang", ring["session"]);
                        tokio::spawn(async move {
                            if let Err(e) = crate::connect::answer(ring, crate::connect::default_shell()).await {
                                std::eprintln!("  connect: {e:#}");
                            }
                        });
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) if p.topic == ota_topic && !p.payload.is_empty() => {
                        let offer: serde_json::Value = serde_json::from_slice(&p.payload).unwrap_or_default();
                        let release = offer["release"].as_str().unwrap_or_default().to_owned();
                        if installing.as_deref() == Some(release.as_str()) {
                            continue;
                        }
                        installing = Some(release.clone());
                        println!("  offer: {} {} {} ({} bytes)", offer["kind"], offer["target"], offer["version"], offer["size"]);
                        let client = client.clone();
                        let topic = ota_status.clone();
                        let fail = ota == Some(true);
                        tokio::spawn(async move {
                            let report = |state: serde_json::Value| {
                                let client = client.clone();
                                let topic = topic.clone();
                                async move {
                                    client.publish(&topic, QoS::AtLeastOnce, false, state.to_string()).await.ok();
                                }
                            };
                            report(json!({ "release": release, "state": "downloading", "progress": 0 })).await;
                            let url = offer["url"].as_str().unwrap_or_default();
                            let body = match reqwest::get(url).await {
                                Ok(r) if r.status().is_success() => r.bytes().await.ok(),
                                _ => None,
                            };
                            let Some(body) = body else {
                                report(json!({ "release": release, "state": "failed", "error": "download failed" })).await;
                                return;
                            };
                            report(json!({ "release": release, "state": "downloading", "progress": 100 })).await;
                            use sha2::Digest as _;
                            if hex::encode(sha2::Sha256::digest(&body)) != offer["sha256"].as_str().unwrap_or_default() {
                                report(json!({ "release": release, "state": "failed", "error": "SHA-256 mismatch" })).await;
                                return;
                            }
                            report(json!({ "release": release, "state": "installing" })).await;
                            tokio::time::sleep(Duration::from_secs(2)).await;
                            if fail {
                                println!("  update {}: rolled back (simulated)", offer["version"]);
                                report(json!({ "release": release, "state": "rolled_back", "error": "watchdog reset after boot (simulated)" })).await;
                            } else {
                                println!("  update {}: installed", offer["version"]);
                                report(json!({ "release": release, "state": "installed", "version": offer["version"] })).await;
                            }
                        });
                    }
                    Ok(Event::Incoming(Packet::Publish(p))) if p.topic == own => {
                        let cmd: serde_json::Value = serde_json::from_slice(&p.payload).unwrap_or_default();
                        let name = cmd["name"].as_str().unwrap_or("");
                        println!("  command {name} {}", cmd["args"]);
                        let ack = match name {
                            // For trying out timeouts and failures.
                            "ignore" => continue,
                            "fail" => json!({ "id": cmd["id"], "ok": false, "error": "simulated failure" }),
                            _ => json!({ "id": cmd["id"], "ok": true, "result": { "done": name, "args": cmd["args"] } }),
                        };
                        client.publish(&ack_topic, QoS::AtLeastOnce, false, ack.to_string()).await?;
                    }
                    Ok(_) => {}
                    Err(e) => bail!("connection lost: {e}"),
                },
            }
        }
    }
    for (_, mut child) in pushing {
        child.kill().await.ok();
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
