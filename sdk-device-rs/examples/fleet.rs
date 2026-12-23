//! A fleet of simulated gateways on one machine, to see how Floor (and this SDK) behave when a
//! whole fleet drops and comes back.
//!
//! ```sh
//! FLOOR_E2E_TOKEN=flp_… cargo run --release -p usefloor-device --example fleet -- \
//!   --url http://127.0.0.1:8080 --project sac --devices 1000 --interval-ms 1000 --run-secs 60
//! ```
//!
//! Every gateway claims itself (with one auto-approve code), connects, and publishes a numbered
//! reading (`seq`) every `--interval-ms` for `--run-secs`. Stop or restart floord, cut the
//! network, fill the disk: whatever you want to try. When the time is up the readings stop,
//! every outbox gets up to `--drain-secs` to empty, and Floor is asked how many readings it has
//! of each device. Anything lost ends the run with exit code 1.
//!
//! `--backlog N` starts every gateway with N readings already waiting (taken one `--interval-ms`
//! apart, up to now), like a site coming back after hours offline.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use floor_device::{Config, Device, DeviceKey, Event, Outbox};
use serde_json::{Value, json};
use tokio::task::JoinSet;

type Failure = Box<dyn std::error::Error + Send + Sync>;

const KIND: &str = "sdk-fleet";
const TYPE: &str = "name = \"SDK fleet test\"\nversion = 1\n\n[telemetry.seq]\ntype = \"int\"\n\n[telemetry.temp_c]\nunit = \"°C\"\ntype = \"float\"\n";

#[derive(Clone)]
struct Args {
    url: String,
    mqtt: Option<String>,
    project: String,
    token: String,
    devices: usize,
    interval: Duration,
    run: Duration,
    drain: Duration,
    backlog: u64,
    keep: bool,
}

fn args() -> Result<Args, Failure> {
    let mut a = Args {
        url: "http://127.0.0.1:8080".into(),
        mqtt: None,
        project: "sac".into(),
        token: std::env::var("FLOOR_E2E_TOKEN").unwrap_or_default(),
        devices: 100,
        interval: Duration::from_secs(1),
        run: Duration::from_secs(30),
        drain: Duration::from_secs(120),
        backlog: 0,
        keep: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        if flag == "--keep" {
            a.keep = true;
            continue;
        }
        let v = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--url" => a.url = v,
            "--mqtt" => a.mqtt = Some(v),
            "--project" => a.project = v,
            "--devices" => a.devices = v.parse()?,
            "--interval-ms" => a.interval = Duration::from_millis(v.parse()?),
            "--run-secs" => a.run = Duration::from_secs(v.parse()?),
            "--drain-secs" => a.drain = Duration::from_secs(v.parse()?),
            "--backlog" => a.backlog = v.parse()?,
            other => return Err(format!("unknown option {other}").into()),
        }
    }
    if a.token.is_empty() {
        return Err("set FLOOR_E2E_TOKEN to a token with write access to the project".into());
    }
    Ok(a)
}

#[derive(Default)]
struct Totals {
    online: AtomicUsize,
    connects: AtomicU64,
    drops: AtomicU64,
    made: AtomicU64,
    dropped: AtomicU64,
    queued: AtomicUsize,
    /// Why connections ended, and how often.
    reasons: std::sync::Mutex<HashMap<String, u64>>,
}

struct Api {
    a: Args,
    http: reqwest::Client,
}

impl Api {
    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Failure> {
        let mut req = self
            .http
            .request(
                method.clone(),
                format!("{}/v1/projects/{}{path}", self.a.url, self.a.project),
            )
            .bearer_auth(&self.a.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await?;
        let status = res.status();
        let text = res.text().await?;
        if !status.is_success() {
            return Err(format!("{method} {path}: {status} {text}").into());
        }
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// How many readings of `seq` Floor has of a device.
    async fn stored(&self, hw: &str, range: &str) -> Result<u64, Failure> {
        let q = self
            .call(
                reqwest::Method::POST,
                "/telemetry/query",
                Some(json!({ "field": "seq", "agg": "count", "devices": [hw], "range": range })),
            )
            .await?;
        Ok(q["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|g| g["points"].as_array().cloned().unwrap_or_default())
            .map(|p| p[1].as_f64().unwrap_or(0.0) as u64)
            .sum())
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

async fn gateway(
    a: Args,
    device: Device,
    totals: Arc<Totals>,
    first: Duration,
    stop_at: Instant,
) -> Result<(String, u64), Failure> {
    let hw = device.config().hardware_id().to_owned();
    // The token can wait out a floord that isn't up yet.
    let mut conn = loop {
        match device.connect().await {
            Ok(c) => break c,
            Err(_) if Instant::now() < stop_at => tokio::time::sleep(Duration::from_secs(1)).await,
            Err(e) => return Err(format!("{hw}: {e}").into()),
        }
    };
    let p = conn.publisher();
    let mut seq = 0u64;
    if a.backlog > 0 {
        let step = a.interval.as_millis() as i64;
        let start = now_ms() - step * a.backlog as i64;
        let all: Vec<Value> = (0..a.backlog)
            .map(|n| json!({ "seq": n + 1, "temp_c": 21.5, "ts": start + step * n as i64 }))
            .collect();
        for part in all.chunks(500) {
            p.telemetry_batch(part).await?;
        }
        seq = a.backlog;
        totals.made.fetch_add(a.backlog, Ordering::Relaxed);
    }
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + first, a.interval);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut up = false;
    loop {
        tokio::select! {
            ev = conn.next() => match ev {
                Some(Event::Connected) => {
                    up = true;
                    totals.online.fetch_add(1, Ordering::Relaxed);
                    totals.connects.fetch_add(1, Ordering::Relaxed);
                }
                Some(Event::Disconnected { reason }) => {
                    if std::mem::take(&mut up) {
                        totals.online.fetch_sub(1, Ordering::Relaxed);
                        totals.drops.fetch_add(1, Ordering::Relaxed);
                    }
                    *totals.reasons.lock().expect("reasons").entry(reason).or_default() += 1;
                }
                Some(Event::Revoked) | None => return Err(format!("{hw}: the connection stopped for good").into()),
                Some(_) => {}
            },
            _ = tick.tick() => {
                if Instant::now() < stop_at {
                    seq += 1;
                    p.telemetry(&json!({ "seq": seq, "temp_c": 21.5 })).await?;
                    totals.made.fetch_add(1, Ordering::Relaxed);
                } else {
                    let s = p.outbox().unwrap_or_default();
                    if s.queued == 0 || Instant::now() > stop_at + a.drain {
                        totals.queued.fetch_add(s.queued, Ordering::Relaxed);
                        totals.dropped.fetch_add(s.dropped_full + s.dropped_old, Ordering::Relaxed);
                        // Give a last live reading time to arrive.
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        conn.close().await;
                        return Ok((hw, seq));
                    }
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Failure> {
    let a = args()?;
    let api = Arc::new(Api {
        a: a.clone(),
        http: reqwest::Client::new(),
    });
    if api
        .call(reqwest::Method::GET, &format!("/device-types/{KIND}"), None)
        .await
        .is_err()
    {
        api.call(
            reqwest::Method::PUT,
            &format!("/device-types/{KIND}"),
            Some(json!({ "source": TYPE })),
        )
        .await?;
    }
    let made = api
        .call(
            reqwest::Method::POST,
            "/claim-codes",
            Some(json!({ "count": 1, "label": "SDK fleet", "auto_approve": true, "max_uses": a.devices, "expires_in_days": 1 })),
        )
        .await?;
    let code = made["codes"][0].as_str().ok_or("no claim code")?.to_owned();

    // Claim, 32 at a time.
    let run = now_ms() / 1000;
    let t = Instant::now();
    let limit = Arc::new(tokio::sync::Semaphore::new(32));
    let mut claims = JoinSet::new();
    for n in 0..a.devices {
        let (a, code, limit) = (a.clone(), code.clone(), limit.clone());
        claims.spawn(async move {
            let _turn = limit.acquire().await?;
            let mut c = Config::new(&a.url, &a.project, format!("FLEET-{run}-{n:05}"))
                .claim_code(code)
                .kind(KIND)
                .firmware_version("fleet-1")
                .outbox(Outbox::new().capacity(20_000));
            if let Some(m) = &a.mqtt {
                c = c.mqtt(m);
            }
            let d = Device::new(c, DeviceKey::generate()?)?;
            let claim = d.claim().await?;
            Ok::<_, Failure>((d, claim.device_id))
        });
    }
    let mut devices = Vec::new();
    let mut ids = Vec::new();
    while let Some(d) = claims.join_next().await {
        let (d, id) = d??;
        devices.push(d);
        ids.push(id);
    }
    println!("claimed {} devices in {:.1?}", devices.len(), t.elapsed());

    let totals = Arc::new(Totals::default());
    let began = Instant::now();
    let stop_at = Instant::now() + a.run;
    let mut fleet = JoinSet::new();
    for (n, d) in devices.into_iter().enumerate() {
        // Readings spread over the interval, as a real fleet's are.
        let first = a.interval * n as u32 / a.devices as u32;
        fleet.spawn(gateway(a.clone(), d, totals.clone(), first, stop_at));
    }
    let watch = {
        let totals = totals.clone();
        tokio::spawn(async move {
            let t = Instant::now();
            let mut every = tokio::time::interval(Duration::from_secs(2));
            loop {
                every.tick().await;
                println!(
                    "{:6.0?} online {:5}  connects {:6}  drops {:6}  readings {:8}",
                    t.elapsed(),
                    totals.online.load(Ordering::Relaxed),
                    totals.connects.load(Ordering::Relaxed),
                    totals.drops.load(Ordering::Relaxed),
                    totals.made.load(Ordering::Relaxed),
                );
            }
        })
    };
    let mut sent: Vec<(String, u64)> = Vec::new();
    let mut failed = 0;
    while let Some(r) = fleet.join_next().await {
        match r? {
            Ok(r) => sent.push(r),
            Err(e) => {
                eprintln!("{e}");
                failed += 1;
            }
        }
    }
    watch.abort();
    println!(
        "drained {:.1?} after the last reading; still queued {}, dropped by the outboxes {}",
        Instant::now().saturating_duration_since(stop_at),
        totals.queued.load(Ordering::Relaxed),
        totals.dropped.load(Ordering::Relaxed)
    );
    let mut reasons: Vec<(String, u64)> = totals.reasons.lock().expect("reasons").drain().collect();
    reasons.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (why, n) in reasons.iter().take(12) {
        println!("  {n:6} × {why}");
    }

    // What Floor has. It writes telemetry a moment after it arrives; up to 6 hours are counted
    // from the readings themselves, longer from the rollups, made once a minute.
    let span = began.elapsed() + a.interval * u32::try_from(a.backlog)?;
    let (range, settle) = match span.as_secs() {
        0..=3300 => ("1h", 3),
        3301..=21_000 => ("6h", 3),
        _ => ("7d", 65),
    };
    tokio::time::sleep(Duration::from_secs(settle)).await;
    let (mut want, mut have, mut short) = (0u64, 0u64, 0u64);
    for (hw, n) in &sent {
        let stored = api.stored(hw, range).await?;
        want += n;
        have += stored;
        if stored < *n {
            short += 1;
        }
    }
    println!(
        "readings made {want}, stored {have}, lost {} ({:.2}%), on {short} of {} devices; {failed} devices failed",
        want.saturating_sub(have),
        want.saturating_sub(have) as f64 * 100.0 / want.max(1) as f64,
        sent.len(),
    );
    if !a.keep {
        for id in ids {
            let _ = api
                .call(
                    reqwest::Method::POST,
                    &format!("/devices/{id}/revoke"),
                    Some(json!({})),
                )
                .await;
            let _ = api
                .call(reqwest::Method::DELETE, &format!("/devices/{id}"), None)
                .await;
        }
    }
    if want > have || failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
