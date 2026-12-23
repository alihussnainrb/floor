//! Typed telemetry: what devices publish on `<project>/<device>/telemetry`, read through their
//! type's definition and stored one row per field (`telemetry.points`), with each device's
//! newest values (`telemetry.latest`) and 5-minute and hourly rollups that floord recomputes for
//! the buckets that got data.
//!
//! A message is a JSON object: the type's fields by name (or at their `from` path), an optional
//! `ts` (unix seconds or milliseconds, or RFC 3339; within the last 7 days, else the time Floor
//! got it) and an optional `v`, the version of the type's definition the device speaks.
//!
//! The MQTT bridge hands QoS 0 messages over without waiting ([`Telemetry::offer`]); past a full
//! queue they're dropped and counted. QoS 1 readings and batches are kept ([`Telemetry::keep`]):
//! the bridge waits until they're written before the broker acknowledges them, so what a device
//! was told Floor has, Floor has. A worker resolves devices and types (cached for a minute),
//! writes in batches (again and again while Postgres is away) and tells listeners (the rules
//! engine) what arrived.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use floor::api::{FieldKind, TelemetryRetention, TypeDefinition};
use floor_core::{Error, Result, projects};
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::{broadcast, mpsc, oneshot};
use uuid::Uuid;

const QUEUE: usize = 20_000;
/// Kept messages (a reading or a whole batch each) waiting for the worker; more wait in line.
const KEPT: usize = 256;
/// Readings of each queue in one write.
const BATCH: usize = 2_000;
/// How often a write that failed for good is halved: enough to single out a few bad readings
/// among thousands, and no more when everything fails.
const MAX_SPLITS: usize = 64;
/// Give a burst this long to gather into one write.
const GATHER: Duration = Duration::from_millis(250);
/// Readings older than this when they arrive are late: only their device's rollups are redone,
/// over the stretch they cover.
const LATE: time::Duration = time::Duration::minutes(10);
const CACHE_FOR: Duration = Duration::from_secs(60);
/// Device time is believed this far back; older readings take the time Floor got them.
const BACK: time::Duration = time::Duration::days(7);
const AHEAD: time::Duration = time::Duration::minutes(5);

struct Raw {
    project: String,
    hardware_id: String,
    payload: Vec<u8>,
    received: OffsetDateTime,
}

/// One message, read through the device's type.
#[derive(Debug, Clone)]
pub struct Reading {
    pub project_id: Uuid,
    pub project: String,
    pub device_id: Uuid,
    pub hardware_id: String,
    pub kind: String,
    pub labels: serde_json::Map<String, Value>,
    pub ts: OffsetDateTime,
    pub values: Vec<(String, f64)>,
    /// The message as sent, for conditions on things the type doesn't store.
    pub message: Value,
}

/// Messages whose sender waits until they're written.
struct Kept {
    raws: Vec<Raw>,
    written: oneshot::Sender<()>,
}

/// What a project's rollups must catch up on.
#[derive(Default)]
struct Dirty {
    /// The earliest reading since the last rollup, of those that came on time.
    since: Option<OffsetDateTime>,
    /// Late readings: per device, the stretch they cover.
    late: HashMap<Uuid, (OffsetDateTime, OffsetDateTime)>,
}

impl Dirty {
    fn on_time(&mut self, ts: OffsetDateTime) {
        self.since = Some(self.since.map_or(ts, |s| s.min(ts)));
    }

    fn late(&mut self, device: Uuid, from: OffsetDateTime, to: OffsetDateTime) {
        let e = self.late.entry(device).or_insert((from, to));
        *e = (e.0.min(from), e.1.max(to));
    }
}

#[derive(Clone)]
struct DeviceInfo {
    id: Uuid,
    project_id: Uuid,
    kind: String,
    labels: serde_json::Map<String, Value>,
    type_version: Option<i32>,
}

#[derive(Default)]
struct Caches {
    devices: HashMap<(String, String), (Instant, Option<DeviceInfo>)>,
    types: HashMap<Uuid, (Instant, HashMap<String, Arc<TypeDefinition>>)>,
}

#[derive(Default)]
pub struct Stats {
    pub received: AtomicU64,
    pub stored: AtomicU64,
    /// Messages dropped because the queue was full or they weren't JSON objects.
    pub dropped: AtomicU64,
    /// Messages from devices without a published type.
    pub untyped: AtomicU64,
}

struct Inner {
    db: PgPool,
    tx: mpsc::Sender<Raw>,
    rx: Mutex<Option<mpsc::Receiver<Raw>>>,
    /// Apart from `tx`, so a fleet's backlog can't crowd out what others send now.
    kept_tx: mpsc::Sender<Kept>,
    kept_rx: Mutex<Option<mpsc::Receiver<Kept>>>,
    events: broadcast::Sender<Arc<Reading>>,
    /// Per project, what was written since the last rollup.
    dirty: Mutex<HashMap<Uuid, Dirty>>,
    caches: Mutex<Caches>,
    stats: Stats,
    geo: crate::geo::Geo,
}

/// The telemetry pipeline; cheap to clone.
#[derive(Clone)]
pub struct Telemetry(Arc<Inner>);

impl Telemetry {
    pub fn new(db: PgPool) -> Self {
        let (tx, rx) = mpsc::channel(QUEUE);
        let (kept_tx, kept_rx) = mpsc::channel(KEPT);
        let (events, _) = broadcast::channel(4096);
        Self(Arc::new(Inner {
            geo: crate::geo::Geo::new(db.clone()),
            db,
            tx,
            rx: Mutex::new(Some(rx)),
            kept_tx,
            kept_rx: Mutex::new(Some(kept_rx)),
            events,
            dirty: Mutex::default(),
            caches: Mutex::default(),
            stats: Stats::default(),
        }))
    }

    pub fn stats(&self) -> &Stats {
        &self.0.stats
    }

    /// Device positions and geofences, which telemetry feeds.
    pub fn geo(&self) -> &crate::geo::Geo {
        &self.0.geo
    }

    /// Hand the rules engine readings made elsewhere (a device's side of a geofence after it
    /// was placed by hand).
    pub fn announce(&self, readings: Vec<Reading>) {
        for r in readings {
            let _ = self.0.events.send(Arc::new(r));
        }
    }

    /// Readings as they arrive (after they're read through the type, before they're written),
    /// and `geofence.<name>` readings of the devices whose position they moved.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Reading>> {
        self.0.events.subscribe()
    }

    /// A message on `<project>/<device>/telemetry`, from the broker. Never waits.
    pub fn offer(
        &self,
        project: &str,
        hardware_id: &str,
        payload: &[u8],
        received: OffsetDateTime,
    ) {
        self.0.stats.received.fetch_add(1, Ordering::Relaxed);
        let raw = Raw {
            project: project.to_owned(),
            hardware_id: hardware_id.to_owned(),
            payload: payload.to_vec(),
            received,
        };
        if self.0.tx.try_send(raw).is_err() {
            self.0.stats.dropped.fetch_add(1, Ordering::Relaxed);
            metrics::counter!("floor_telemetry_dropped_total").increment(1);
        }
    }

    /// Take a device's readings and wait until they're written: true once Postgres has them (or
    /// they're of a kind it never stores: not JSON, no type, no such device). It waits as long
    /// as it takes, through a database restart too; false only when floord is stopping.
    pub async fn keep(
        &self,
        project: &str,
        hardware_id: &str,
        payloads: Vec<Vec<u8>>,
        received: OffsetDateTime,
    ) -> bool {
        self.0
            .stats
            .received
            .fetch_add(payloads.len() as u64, Ordering::Relaxed);
        let raws = payloads
            .into_iter()
            .map(|payload| Raw {
                project: project.to_owned(),
                hardware_id: hardware_id.to_owned(),
                payload,
                received,
            })
            .collect();
        let (written, done) = oneshot::channel();
        self.0.kept_tx.send(Kept { raws, written }).await.is_ok() && done.await.is_ok()
    }

    /// Forget cached types (after one is published) so the next message reads the new one.
    pub fn forget_types(&self) {
        self.0.caches.lock().expect("telemetry lock").types.clear();
    }

    /// Forget cached devices (after one changes type or labels).
    pub fn forget_devices(&self) {
        self.0
            .caches
            .lock()
            .expect("telemetry lock")
            .devices
            .clear();
    }

    /// Start the writer, the rollups and the daily housekeeping.
    pub fn spawn(&self) {
        let rx = self.0.rx.lock().expect("telemetry lock").take();
        let kept = self.0.kept_rx.lock().expect("telemetry lock").take();
        if let (Some(rx), Some(kept)) = (rx, kept) {
            tokio::spawn(writer(self.clone(), rx, kept));
        }
        tokio::spawn(rollups(self.clone()));
        tokio::spawn(housekeeping(self.clone()));
    }

    /// Write what's queued now (tests; the worker does this on its own).
    pub async fn drain(&self) -> Result<usize> {
        let mut batch = Vec::new();
        let mut waiting = Vec::new();
        if let Some(rx) = self.0.rx.lock().expect("telemetry lock").as_mut() {
            while let Ok(r) = rx.try_recv() {
                batch.push(r);
            }
        }
        if let Some(rx) = self.0.kept_rx.lock().expect("telemetry lock").as_mut() {
            while let Ok(k) = rx.try_recv() {
                batch.extend(k.raws);
                waiting.push(k.written);
            }
        }
        self.write(&batch).await?;
        for w in waiting {
            let _ = w.send(());
        }
        Ok(batch.len())
    }

    async fn device(&self, project: &str, hw: &str) -> Result<Option<DeviceInfo>> {
        let key = (project.to_owned(), hw.to_owned());
        if let Some((at, d)) = self
            .0
            .caches
            .lock()
            .expect("telemetry lock")
            .devices
            .get(&key)
            && at.elapsed() < CACHE_FOR
        {
            return Ok(d.clone());
        }
        #[allow(clippy::type_complexity)]
        let row: Option<(
            Uuid,
            Uuid,
            String,
            sqlx::types::Json<serde_json::Map<String, Value>>,
            Option<i32>,
        )> = sqlx::query_as(
            "SELECT d.id, d.project_id, d.kind, d.labels, d.type_version
                 FROM devices.devices d JOIN core.projects p ON p.id = d.project_id
                 WHERE p.slug = $1 AND d.hardware_id = $2 AND d.status = 'active'",
        )
        .bind(project)
        .bind(hw)
        .fetch_optional(&self.0.db)
        .await?;
        let info = row.map(|(id, project_id, kind, labels, type_version)| DeviceInfo {
            id,
            project_id,
            kind,
            labels: labels.0,
            type_version,
        });
        self.0
            .caches
            .lock()
            .expect("telemetry lock")
            .devices
            .insert(key, (Instant::now(), info.clone()));
        Ok(info)
    }

    async fn types(&self, project_id: Uuid) -> Result<HashMap<String, Arc<TypeDefinition>>> {
        if let Some((at, t)) = self
            .0
            .caches
            .lock()
            .expect("telemetry lock")
            .types
            .get(&project_id)
            && at.elapsed() < CACHE_FOR
        {
            return Ok(t.clone());
        }
        let defs: HashMap<String, Arc<TypeDefinition>> =
            crate::types::definitions(&self.0.db, project_id)
                .await?
                .into_iter()
                .map(|(slug, d)| (slug, Arc::new(d)))
                .collect();
        self.0
            .caches
            .lock()
            .expect("telemetry lock")
            .types
            .insert(project_id, (Instant::now(), defs.clone()));
        Ok(defs)
    }

    /// Read messages through their types and write them. Nothing is counted or announced until
    /// it's all written, so trying again after a failure is safe (points are kept once).
    async fn write(&self, batch: &[Raw]) -> Result<()> {
        let mut readings = Vec::new();
        let (mut unreadable, mut untyped) = (0u64, 0u64);
        let mut versions: Vec<(Uuid, i32)> = Vec::new();
        for raw in batch {
            let Ok(message) = serde_json::from_slice::<Value>(&raw.payload) else {
                unreadable += 1;
                continue;
            };
            if !message.is_object() {
                unreadable += 1;
                continue;
            }
            let Some(device) = self.device(&raw.project, &raw.hardware_id).await? else {
                continue;
            };
            let types = self.types(device.project_id).await?;
            let Some(def) = types.get(&device.kind) else {
                untyped += 1;
                continue;
            };
            if let Some(v) = message.get("v").and_then(Value::as_i64)
                && let Ok(v) = i32::try_from(v)
                && v >= 1
                && device.type_version != Some(v)
            {
                versions.push((device.id, v));
            }
            let values = read_fields(def, &message);
            if values.is_empty() {
                continue;
            }
            readings.push(Reading {
                project_id: device.project_id,
                project: raw.project.clone(),
                device_id: device.id,
                hardware_id: raw.hardware_id.clone(),
                kind: device.kind,
                labels: device.labels,
                ts: message_time(&message, raw.received),
                values,
                message,
            });
        }
        if !versions.is_empty() {
            let (ids, vs): (Vec<Uuid>, Vec<i32>) = versions.into_iter().unzip();
            sqlx::query(
                "UPDATE devices.devices d SET type_version = u.v
                 FROM unnest($1::uuid[], $2::int[]) AS u(id, v) WHERE d.id = u.id",
            )
            .bind(&ids)
            .bind(&vs)
            .execute(&self.0.db)
            .await?;
            self.forget_devices();
        }
        if readings.is_empty() {
            self.0
                .stats
                .dropped
                .fetch_add(unreadable, Ordering::Relaxed);
            self.0.stats.untyped.fetch_add(untyped, Ordering::Relaxed);
            return Ok(());
        }
        let mut project_ids = Vec::new();
        let mut device_ids = Vec::new();
        let mut fields = Vec::new();
        let mut times = Vec::new();
        let mut values = Vec::new();
        let mut latest: HashMap<(Uuid, String), (Uuid, OffsetDateTime, f64)> = HashMap::new();
        for r in &readings {
            for (f, v) in &r.values {
                project_ids.push(r.project_id);
                device_ids.push(r.device_id);
                fields.push(f.clone());
                times.push(r.ts);
                values.push(*v);
                let e = latest
                    .entry((r.device_id, f.clone()))
                    .or_insert((r.project_id, r.ts, *v));
                if r.ts > e.1 {
                    *e = (r.project_id, r.ts, *v);
                }
            }
        }
        let stored = sqlx::query(
            "INSERT INTO telemetry.points (project_id, device_id, field, ts, value)
             SELECT * FROM unnest($1::uuid[], $2::uuid[], $3::text[], $4::timestamptz[], $5::float8[])
             ON CONFLICT DO NOTHING",
        )
        .bind(&project_ids)
        .bind(&device_ids)
        .bind(&fields)
        .bind(&times)
        .bind(&values)
        .execute(&self.0.db)
        .await?
        .rows_affected();
        let mut l = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for ((device, field), (project, ts, value)) in latest {
            l.0.push(project);
            l.1.push(device);
            l.2.push(field);
            l.3.push(ts);
            l.4.push(value);
        }
        // A device deleted while its readings waited here is skipped: its foreign key would
        // otherwise fail the whole write, everyone else's latest values with it.
        sqlx::query(
            "INSERT INTO telemetry.latest (project_id, device_id, field, ts, value)
             SELECT u.* FROM unnest($1::uuid[], $2::uuid[], $3::text[], $4::timestamptz[], $5::float8[])
                    AS u(project_id, device_id, field, ts, value)
              WHERE EXISTS (SELECT 1 FROM devices.devices d WHERE d.id = u.device_id)
             ON CONFLICT (device_id, field) DO UPDATE SET ts = excluded.ts, value = excluded.value
             WHERE telemetry.latest.ts < excluded.ts",
        )
        .bind(&l.0)
        .bind(&l.1)
        .bind(&l.2)
        .bind(&l.3)
        .bind(&l.4)
        .execute(&self.0.db)
        .await?;
        self.0.stats.stored.fetch_add(stored, Ordering::Relaxed);
        self.0
            .stats
            .dropped
            .fetch_add(unreadable, Ordering::Relaxed);
        self.0.stats.untyped.fetch_add(untyped, Ordering::Relaxed);
        {
            let on_time = OffsetDateTime::now_utc() - LATE;
            let mut dirty = self.0.dirty.lock().expect("telemetry lock");
            for r in &readings {
                let e = dirty.entry(r.project_id).or_default();
                if r.ts < on_time {
                    e.late(r.device_id, r.ts, r.ts);
                } else {
                    e.on_time(r.ts);
                }
            }
        }
        let sides = match self.0.geo.on_readings(&readings).await {
            Ok(sides) => sides,
            Err(e) => {
                tracing::warn!(error = %e, "reading device positions failed");
                Vec::new()
            }
        };
        for r in readings.into_iter().chain(sides) {
            let _ = self.0.events.send(Arc::new(r));
        }
        Ok(())
    }

    /// Write these readings: they have nowhere else to go. A failure that trying again can't mend
    /// halves the batch, and the halves again, until what's bad is on its own: one project's bad
    /// reading doesn't cost others theirs. That much is logged, counted and given up on.
    async fn write_through(&self, batch: &[Raw]) {
        let mut splits = MAX_SPLITS;
        let mut parts = vec![batch];
        while let Some(part) = parts.pop() {
            let Err(e) = self.write_patiently(part).await else {
                continue;
            };
            if part.len() > 1 && splits > 0 {
                splits -= 1;
                let (first, second) = part.split_at(part.len() / 2);
                parts.push(second);
                parts.push(first);
                continue;
            }
            let lost = part.len() as u64;
            tracing::error!(error = %e, readings = lost, project = %part[0].project, "writing telemetry failed; these readings are lost");
            self.0.stats.dropped.fetch_add(lost, Ordering::Relaxed);
            metrics::counter!("floor_telemetry_dropped_total").increment(lost);
        }
    }

    /// Write, again and again while the database is away.
    async fn write_patiently(&self, batch: &[Raw]) -> Result<()> {
        let mut pause = Duration::from_millis(500);
        let mut told = false;
        loop {
            match self.write(batch).await {
                Err(e) if e.is_transient() => {
                    if !told {
                        tracing::warn!(error = %e, readings = batch.len(), "the database is away; telemetry waits");
                        told = true;
                    }
                    tokio::time::sleep(pause).await;
                    pause = (pause * 2).min(Duration::from_secs(5));
                }
                done => {
                    if told && done.is_ok() {
                        tracing::info!("telemetry is being written again");
                    }
                    return done;
                }
            }
        }
    }

    /// Recompute the rollups each project needs: everyone's since its earliest new reading (at
    /// least the last 10 minutes, for projects that got any), and for late readings only their
    /// devices' over the stretch they cover: one gateway back from days offline doesn't make
    /// the whole project's days be counted again.
    pub async fn roll_up(&self) -> Result<()> {
        let dirty: Vec<(Uuid, Dirty)> = self
            .0
            .dirty
            .lock()
            .expect("telemetry lock")
            .drain()
            .collect();
        let floor = OffsetDateTime::now_utc() - LATE;
        let mut failed = None;
        for (project, d) in dirty {
            let done = async {
                if let Some(since) = d.since {
                    roll_up_project(&self.0.db, project, since.min(floor)).await?;
                }
                roll_up_late(&self.0.db, &d.late).await
            }
            .await;
            if let Err(e) = done {
                // Try again next time.
                let mut all = self.0.dirty.lock().expect("telemetry lock");
                let again = all.entry(project).or_default();
                if let Some(since) = d.since {
                    again.on_time(since);
                }
                for (device, (from, to)) in d.late {
                    again.late(device, from, to);
                }
                failed = Some(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

/// A field's value in a message: at its `from` path, its name or its old name, scaled.
fn read_fields(def: &TypeDefinition, message: &Value) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for f in &def.telemetry {
        let found = match &f.from {
            Some(path) => lookup(message, path),
            None => message
                .get(&f.name)
                .or_else(|| f.renamed_from.as_ref().and_then(|o| message.get(o))),
        };
        let Some(v) = found else { continue };
        let n = match v {
            Value::Number(n) => n.as_f64(),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        };
        let Some(mut n) = n.filter(|n| n.is_finite()) else {
            continue;
        };
        if let Some(m) = f.mul {
            n *= m;
        }
        if let Some(d) = f.div {
            n /= d;
        }
        if matches!(f.kind, FieldKind::Int) {
            n = n.round();
        }
        out.push((f.name.clone(), n));
    }
    out
}

fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |v, k| v.get(k))
}

fn message_time(message: &Value, received: OffsetDateTime) -> OffsetDateTime {
    let ts = match message.get("ts") {
        Some(Value::Number(n)) => n.as_f64().and_then(|t| {
            let secs = if t > 1e11 { t / 1000.0 } else { t };
            OffsetDateTime::from_unix_timestamp_nanos((secs * 1e9) as i128).ok()
        }),
        Some(Value::String(s)) => {
            OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
        }
        _ => None,
    };
    ts.filter(|t| *t > received - BACK && *t < received + AHEAD)
        .unwrap_or(received)
}

async fn writer(t: Telemetry, mut rx: mpsc::Receiver<Raw>, mut kept: mpsc::Receiver<Kept>) {
    loop {
        let mut batch: Vec<Raw> = Vec::with_capacity(BATCH);
        let mut waiting: Vec<oneshot::Sender<()>> = Vec::new();
        tokio::select! {
            r = rx.recv() => match r {
                Some(r) => batch.push(r),
                None => return,
            },
            k = kept.recv() => match k {
                Some(k) => {
                    batch.extend(k.raws);
                    waiting.push(k.written);
                }
                None => return,
            },
        }
        // A full batch of each goes at once; less gets a moment to gather more.
        let mut take = |batch: &mut Vec<Raw>, waiting: &mut Vec<oneshot::Sender<()>>| {
            let mut live = 0;
            while live < BATCH
                && let Ok(r) = rx.try_recv()
            {
                batch.push(r);
                live += 1;
            }
            let mut held = 0;
            while held < BATCH
                && let Ok(k) = kept.try_recv()
            {
                held += k.raws.len();
                batch.extend(k.raws);
                waiting.push(k.written);
            }
        };
        take(&mut batch, &mut waiting);
        if batch.len() < BATCH {
            tokio::time::sleep(GATHER).await;
            take(&mut batch, &mut waiting);
        }
        t.write_through(&batch).await;
        for w in waiting {
            let _ = w.send(());
        }
    }
}

/// Redo single devices' rollups over the stretches their late readings cover.
async fn roll_up_late(
    db: &PgPool,
    late: &HashMap<Uuid, (OffsetDateTime, OffsetDateTime)>,
) -> Result<()> {
    let all: Vec<_> = late.iter().collect();
    for some in all.chunks(200) {
        let devices: Vec<Uuid> = some.iter().map(|(d, _)| **d).collect();
        let from: Vec<OffsetDateTime> = some.iter().map(|(_, r)| r.0).collect();
        let to: Vec<OffsetDateTime> = some.iter().map(|(_, r)| r.1).collect();
        let mut tx = db.begin().await?;
        sqlx::query(
            "INSERT INTO telemetry.rollup_5m (project_id, device_id, field, bucket, n, sum, min, max)
             SELECT x.* FROM unnest($1::uuid[], $2::timestamptz[], $3::timestamptz[]) AS u(device, lo, hi)
             CROSS JOIN LATERAL (
                SELECT p.project_id, p.device_id, p.field,
                       date_bin('5 minutes', p.ts, timestamptz '2000-01-01 00:00:00+00') AS bucket,
                       count(*), sum(p.value), min(p.value), max(p.value)
                FROM telemetry.points p
                WHERE p.device_id = u.device
                  AND p.ts >= date_bin('5 minutes', u.lo, timestamptz '2000-01-01 00:00:00+00')
                  AND p.ts < date_bin('5 minutes', u.hi, timestamptz '2000-01-01 00:00:00+00') + interval '5 minutes'
                GROUP BY 1, 2, 3, 4) x
             ON CONFLICT (device_id, field, bucket) DO UPDATE
             SET n = excluded.n, sum = excluded.sum, min = excluded.min, max = excluded.max",
        )
        .bind(&devices)
        .bind(&from)
        .bind(&to)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO telemetry.rollup_1h (project_id, device_id, field, bucket, n, sum, min, max)
             SELECT x.* FROM unnest($1::uuid[], $2::timestamptz[], $3::timestamptz[]) AS u(device, lo, hi)
             CROSS JOIN LATERAL (
                SELECT r.project_id, r.device_id, r.field, date_trunc('hour', r.bucket) AS hour,
                       sum(r.n), sum(r.sum), min(r.min), max(r.max)
                FROM telemetry.rollup_5m r
                WHERE r.device_id = u.device
                  AND r.bucket >= date_trunc('hour', u.lo)
                  AND r.bucket < date_trunc('hour', u.hi) + interval '1 hour'
                GROUP BY 1, 2, 3, 4) x
             ON CONFLICT (device_id, field, bucket) DO UPDATE
             SET n = excluded.n, sum = excluded.sum, min = excluded.min, max = excluded.max",
        )
        .bind(&devices)
        .bind(&from)
        .bind(&to)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn roll_up_project(db: &PgPool, project: Uuid, from: OffsetDateTime) -> Result<()> {
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO telemetry.rollup_5m (project_id, device_id, field, bucket, n, sum, min, max)
         SELECT project_id, device_id, field,
                date_bin('5 minutes', ts, timestamptz '2000-01-01 00:00:00+00'),
                count(*), sum(value), min(value), max(value)
         FROM telemetry.points
         WHERE project_id = $1
           AND ts >= date_bin('5 minutes', $2::timestamptz, timestamptz '2000-01-01 00:00:00+00')
         GROUP BY 1, 2, 3, 4
         ON CONFLICT (device_id, field, bucket) DO UPDATE
         SET n = excluded.n, sum = excluded.sum, min = excluded.min, max = excluded.max",
    )
    .bind(project)
    .bind(from)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO telemetry.rollup_1h (project_id, device_id, field, bucket, n, sum, min, max)
         SELECT project_id, device_id, field, date_trunc('hour', bucket),
                sum(n), sum(sum), min(min), max(max)
         FROM telemetry.rollup_5m
         WHERE project_id = $1 AND bucket >= date_trunc('hour', $2::timestamptz)
         GROUP BY 1, 2, 3, 4
         ON CONFLICT (device_id, field, bucket) DO UPDATE
         SET n = excluded.n, sum = excluded.sum, min = excluded.min, max = excluded.max",
    )
    .bind(project)
    .bind(from)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn rollups(t: Telemetry) {
    // After a restart, redo the last two hours of projects that were reporting.
    match sqlx::query_scalar::<_, Uuid>(
        "SELECT DISTINCT project_id FROM telemetry.latest WHERE ts > now() - interval '2 hours'",
    )
    .fetch_all(&t.0.db)
    .await
    {
        Ok(ids) => {
            let since = OffsetDateTime::now_utc() - time::Duration::hours(2);
            let mut d = t.0.dirty.lock().expect("telemetry lock");
            for id in ids {
                d.entry(id).or_default().on_time(since);
            }
        }
        Err(e) => tracing::warn!(error = %e, "reading recent telemetry failed"),
    }
    let mut every = tokio::time::interval(Duration::from_secs(60));
    loop {
        every.tick().await;
        if let Err(e) = t.roll_up().await {
            tracing::warn!(error = %e, "telemetry rollups failed");
        }
    }
}

/// Partitions ahead, and at 03:00 UTC, retention.
async fn housekeeping(t: Telemetry) {
    let mut last_compaction: Option<OffsetDateTime> = None;
    let mut every = tokio::time::interval(Duration::from_secs(3600));
    loop {
        every.tick().await;
        if let Err(e) = sqlx::query_scalar::<_, i32>("SELECT telemetry.ensure_partitions(8, 3)")
            .fetch_one(&t.0.db)
            .await
        {
            tracing::warn!(error = %e, "making telemetry partitions failed");
        }
        let now = OffsetDateTime::now_utc();
        let due =
            now.hour() == 3 && last_compaction.is_none_or(|l| now - l > time::Duration::hours(20));
        if due {
            match compact(&t.0.db).await {
                Ok(()) => last_compaction = Some(now),
                Err(e) => tracing::warn!(error = %e, "telemetry compaction failed"),
            }
            if let Err(e) = crate::geo::prune(&t.0.db).await {
                tracing::warn!(error = %e, "pruning device trails failed");
            }
        }
    }
}

/// Delete what each project's retention has passed, and drop whole days nobody keeps.
pub async fn compact(db: &PgPool) -> Result<()> {
    let projects: Vec<(Uuid, i32, i32, Option<i32>)> = sqlx::query_as(
        "SELECT p.id, coalesce(r.raw_days, 30), coalesce(r.rollup_days, 365), r.hourly_days
         FROM core.projects p LEFT JOIN telemetry.retention r ON r.project_id = p.id
         WHERE EXISTS (SELECT 1 FROM telemetry.latest l WHERE l.project_id = p.id)",
    )
    .fetch_all(db)
    .await?;
    for (id, raw, rollup, hourly) in &projects {
        sqlx::query(
            "DELETE FROM telemetry.points WHERE project_id = $1
             AND ts < now() - make_interval(days => $2)",
        )
        .bind(id)
        .bind(raw)
        .execute(db)
        .await?;
        sqlx::query(
            "DELETE FROM telemetry.rollup_5m WHERE project_id = $1
             AND bucket < now() - make_interval(days => $2)",
        )
        .bind(id)
        .bind(rollup)
        .execute(db)
        .await?;
        if let Some(h) = hourly {
            sqlx::query(
                "DELETE FROM telemetry.rollup_1h WHERE project_id = $1
                 AND bucket < now() - make_interval(days => $2)",
            )
            .bind(id)
            .bind(h)
            .execute(db)
            .await?;
        }
    }
    let keep = projects.iter().map(|p| p.1).max().unwrap_or(30).max(8);
    sqlx::query_scalar::<_, i32>(
        "SELECT telemetry.drop_partitions_before(
            ((now() AT TIME ZONE 'UTC')::date - $1::int))",
    )
    .bind(keep)
    .fetch_one(db)
    .await?;
    Ok(())
}

pub async fn retention(db: &PgPool, slug: &str) -> Result<TelemetryRetention> {
    let project = projects::id_for_slug(db, slug).await?;
    let row: Option<(i32, i32, Option<i32>, String)> = sqlx::query_as(
        "SELECT raw_days, rollup_days, hourly_days, updated_by
         FROM telemetry.retention WHERE project_id = $1",
    )
    .bind(project)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        Some((raw_days, rollup_days, hourly_days, updated_by)) => TelemetryRetention {
            raw_days,
            rollup_days,
            hourly_days,
            updated_by,
        },
        None => TelemetryRetention {
            raw_days: 30,
            rollup_days: 365,
            hourly_days: None,
            updated_by: String::new(),
        },
    })
}

pub async fn set_retention(
    db: &PgPool,
    slug: &str,
    r: TelemetryRetention,
    by: &str,
) -> Result<TelemetryRetention> {
    if !(1..=90).contains(&r.raw_days) {
        return Err(Error::invalid("raw readings are kept 1-90 days"));
    }
    if !(7..=1830).contains(&r.rollup_days) {
        return Err(Error::invalid("5-minute rollups are kept 7-1830 days"));
    }
    if r.hourly_days.is_some_and(|h| !(30..=36_500).contains(&h)) {
        return Err(Error::invalid(
            "hourly rollups are kept 30 days or more, or forever",
        ));
    }
    if r.rollup_days < r.raw_days {
        return Err(Error::invalid(
            "keep 5-minute rollups at least as long as raw readings",
        ));
    }
    if r.hourly_days.is_some_and(|h| h < r.rollup_days) {
        return Err(Error::invalid(
            "keep hourly rollups at least as long as 5-minute ones",
        ));
    }
    let project = projects::id_for_slug(db, slug).await?;
    sqlx::query(
        "INSERT INTO telemetry.retention (project_id, raw_days, rollup_days, hourly_days, updated_by)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (project_id) DO UPDATE SET raw_days = $2, rollup_days = $3,
             hourly_days = $4, updated_by = $5, updated_at = now()",
    )
    .bind(project)
    .bind(r.raw_days)
    .bind(r.rollup_days)
    .bind(r.hourly_days)
    .bind(by)
    .execute(db)
    .await?;
    retention(db, slug).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_paths_old_names_and_scales() {
        let def = crate::types::parse(
            r#"
name = "T"
version = 1
[telemetry.power_w]
renamed_from = "lamp_w"
[telemetry.lamp_hours]
type = "counter"
from = "status.lamp_on_s"
div = 3600
[telemetry.on]
type = "bool"
"#,
        )
        .unwrap();
        let m = serde_json::json!({"lamp_w": 86.5, "status": {"lamp_on_s": 7200}, "on": true});
        assert_eq!(
            read_fields(&def, &m),
            vec![
                ("power_w".to_owned(), 86.5),
                ("lamp_hours".to_owned(), 2.0),
                ("on".to_owned(), 1.0)
            ]
        );
    }

    #[test]
    fn believes_device_time_only_nearby() {
        let now = OffsetDateTime::now_utc();
        let ms = (now.unix_timestamp() - 60) * 1000;
        let t = message_time(&serde_json::json!({ "ts": ms }), now);
        assert_eq!(t.unix_timestamp(), now.unix_timestamp() - 60);
        let old = message_time(&serde_json::json!({ "ts": 1_000_000_000 }), now);
        assert_eq!(old, now);
    }
}
