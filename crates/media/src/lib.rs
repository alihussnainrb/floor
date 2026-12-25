//! Floor media: the control plane over MediaMTX.
//!
//! - **Cameras** are streams a project's devices push (SRT, RTSP or WHIP) to
//!   `<project>/<device>/<stream>`, with the device's own token.
//! - **Viewer leases** make on-demand cameras push only while someone watches: a lease names
//!   cameras, is renewed every 30 s and lapses after 60; a camera stops 30 s after its last lease.
//!   Floor tells each device which streams to push through its desired config
//!   (`media.push: ["cam1", …]`). The lease hands back a short viewer token that MediaMTX accepts
//!   for reading (WHEP) those cameras only.
//! - **Status** comes from MediaMTX's API every 5 s: publishing or not, bitrate, readers.
//! - **Snapshots**: one JPEG frame through ffmpeg, waking an idle camera briefly if needed.
//! - **Recording**: MediaMTX records cameras marked `record` in segments; Floor uploads finished
//!   segments to the project's blob storage and deletes them after `record_days`.
//! - **MediaMTX itself** runs only while a project has a camera, when Floor is given its unit
//!   ([`MediaConfig::unit`]).

pub mod cameras;
pub mod http;
pub mod leases;
mod mtx;
pub mod recordings;
mod server;
pub mod snapshot;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use floor::api::PatchConfig;
use floor_core::SecretBox;
use sqlx::PgPool;
use tokio::sync::Notify;
use uuid::Uuid;

/// Wanted but not publishing for this long: offline.
const OFFLINE_AFTER: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct MediaConfig {
    /// MediaMTX's control API, e.g. `http://127.0.0.1:9997`.
    pub api_url: String,
    /// Where viewers reach MediaMTX's WebRTC (WHEP) endpoints: a gateway `media` route, e.g.
    /// `https://media.example.com`.
    pub whep_base: String,
    /// MediaMTX's RTSP listener as floord reaches it, for snapshots: `rtsp://127.0.0.1:8554`.
    pub rtsp_url: String,
    /// ffmpeg, for snapshots. `None` turns snapshots off.
    pub ffmpeg: Option<String>,
    /// Where MediaMTX writes recordings, as MediaMTX sees it (`/recordings`)...
    pub mtx_recordings_path: String,
    /// ...and as floord sees the same folder. `None` leaves recordings on MediaMTX's disk only.
    pub recordings_dir: Option<PathBuf>,
    /// Recording segment length, e.g. `5m`.
    pub segment: String,
    /// MediaMTX's systemd unit, e.g. `mediamtx.service`: Floor starts it with the first camera
    /// and stops it after the last one. `None`: MediaMTX is always running, and not Floor's to
    /// start.
    pub unit: Option<String>,
    /// The `systemctl` that does it.
    pub systemctl: PathBuf,
    /// Below this, a publishing camera shows as weak.
    pub weak_kbps: i64,
    /// A lease lapses this long after its last renewal (viewers renew at half of it).
    pub lease_ttl: Duration,
    /// A camera keeps pushing this long after its last lease ends.
    pub grace: Duration,
}

impl MediaConfig {
    pub fn dev() -> Self {
        Self {
            api_url: "http://127.0.0.1:9997".into(),
            whep_base: "http://127.0.0.1:8889".into(),
            rtsp_url: "rtsp://127.0.0.1:8554".into(),
            ffmpeg: Some("ffmpeg".into()),
            mtx_recordings_path: "/recordings".into(),
            recordings_dir: None,
            segment: "5m".into(),
            unit: None,
            systemctl: "systemctl".into(),
            weak_kbps: 300,
            lease_ttl: Duration::from_secs(60),
            grace: Duration::from_secs(30),
        }
    }
}

/// What MediaMTX last said about a path.
#[derive(Debug, Clone, Default)]
pub(crate) struct PathStatus {
    pub ready: bool,
    pub since: Option<time::OffsetDateTime>,
    pub bytes: u64,
    pub kbps: Option<i64>,
    pub readers: i64,
    pub tracks: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Live {
    pub reachable: bool,
    /// Whether Floor last started (`true`) or stopped MediaMTX's unit; `None` before the first
    /// time, and after a failure, which is then tried again.
    pub running: Option<bool>,
    pub paths: HashMap<String, PathStatus>,
    pub polled_at: Option<Instant>,
    /// Camera → when it started being wanted this time.
    pub wanted_since: HashMap<Uuid, Instant>,
    /// Device → the streams Floor last told it to push.
    pub pushed: HashMap<Uuid, Vec<String>>,
    /// Paths Floor last configured for recording, with their days kept.
    pub recording: HashMap<String, i32>,
}

#[derive(Clone)]
pub struct MediaState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub config: Arc<MediaConfig>,
    pub(crate) issuer: String,
    pub(crate) realtime: floor_realtime::RealtimeState,
    pub(crate) data: Option<floor_data::DataState>,
    pub(crate) http: reqwest::Client,
    pub(crate) live: Arc<RwLock<Live>>,
    /// Camera → the last snapshot (JPEG) and when it was taken.
    pub(crate) snapshots: Arc<Mutex<HashMap<Uuid, (Instant, bytes::Bytes)>>>,
    /// Wakes the push reconciler.
    pub(crate) wake: Arc<Notify>,
}

impl MediaState {
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        config: MediaConfig,
        realtime: floor_realtime::RealtimeState,
        issuer: &str,
    ) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(3))
            .build()?;
        Ok(Self {
            db,
            secrets,
            config: Arc::new(config),
            issuer: issuer.trim_end_matches('/').to_owned(),
            realtime,
            data: None,
            http,
            live: Arc::default(),
            snapshots: Arc::default(),
            wake: Arc::default(),
        })
    }

    /// Upload recordings to the projects' blob storage.
    pub fn with_data(mut self, data: floor_data::DataState) -> Self {
        self.data = Some(data);
        self
    }

    /// Poll MediaMTX, keep devices' push lists in step with leases, record and upload.
    pub fn spawn_workers(&self) {
        let s = self.clone();
        tokio::spawn(async move {
            // What devices were last told survives a restart.
            if let Err(e) = s.load_pushed().await {
                tracing::warn!(error = %e, "reading devices' media.push failed");
            }
            loop {
                s.tick().await;
                tokio::select! {
                    () = s.wake.notified() => {}
                    () = tokio::time::sleep(POLL) => {}
                }
            }
        });
        let s = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tick.tick().await;
                if let Err(e) = recordings::upload_finished(&s).await {
                    tracing::warn!(error = %e, "uploading recordings failed");
                }
                if let Err(e) = recordings::sweep(&s).await {
                    tracing::warn!(error = %e, "deleting old recordings failed");
                }
            }
        });
    }

    /// One round: poll, expire leases, reconcile pushes and recording.
    pub async fn tick(&self) {
        // Before devices are told to push: MediaMTX is there by the time they do.
        if self.run_server().await {
            self.poll().await;
        }
        if let Err(e) = leases::expire(self).await {
            tracing::warn!(error = %e, "expiring viewer leases failed");
        }
        if let Err(e) = self.reconcile().await {
            tracing::warn!(error = %e, "updating cameras' push lists failed");
        }
        if let Err(e) = self.reconcile_recording().await {
            tracing::debug!(error = %e, "configuring recording failed");
        }
    }

    async fn poll(&self) {
        let result = self.paths().await;
        let mut live = self.live.write().expect("live lock");
        let now = Instant::now();
        let elapsed = live.polled_at.map(|t| now.duration_since(t).as_secs_f64());
        live.polled_at = Some(now);
        match result {
            Ok(items) => {
                live.reachable = true;
                let mut next = HashMap::new();
                for (name, item) in items {
                    let prev = live.paths.get(&name);
                    let kbps = match (prev, elapsed) {
                        (Some(p), Some(secs)) if item.ready && p.ready && secs > 0.0 => Some(
                            ((item.bytes_received.saturating_sub(p.bytes)) as f64 * 8.0
                                / 1000.0
                                / secs) as i64,
                        ),
                        _ => None,
                    };
                    let since = match prev {
                        Some(p) if p.ready && item.ready => p.since,
                        _ if item.ready => Some(time::OffsetDateTime::now_utc()),
                        _ => None,
                    };
                    next.insert(
                        name,
                        PathStatus {
                            ready: item.ready,
                            since,
                            bytes: item.bytes_received,
                            kbps,
                            readers: item.readers.len() as i64,
                            tracks: item.tracks,
                        },
                    );
                }
                live.paths = next;
            }
            Err(e) => {
                if live.reachable {
                    tracing::warn!(error = %e, "MediaMTX's API isn't answering");
                }
                live.reachable = false;
            }
        }
    }

    async fn load_pushed(&self) -> anyhow::Result<()> {
        let rows: Vec<(Uuid, Option<serde_json::Value>)> = sqlx::query_as(
            "SELECT DISTINCT d.id, d.desired -> 'media.push'
               FROM devices.devices d JOIN media.cameras c ON c.device_id = d.id",
        )
        .fetch_all(&self.db)
        .await?;
        let mut live = self.live.write().expect("live lock");
        for (id, v) in rows {
            let list = v
                .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
                .unwrap_or_default();
            live.pushed.insert(id, list);
        }
        Ok(())
    }

    /// Tell each device which of its streams to push: recorded and always-on cameras, cameras
    /// with an open lease, and those whose last lease ended under 30 s ago.
    pub(crate) async fn reconcile(&self) -> anyhow::Result<()> {
        #[derive(sqlx::FromRow)]
        struct Row {
            id: Uuid,
            device_id: Uuid,
            slug: String,
            hardware_id: String,
            stream: String,
            always: bool,
            leased: bool,
        }
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT c.id, c.device_id, p.slug, d.hardware_id, c.stream,
                    (c.record OR NOT c.on_demand) AS always,
                    -- Open leases, and those that ended or lapsed less than the grace ago.
                    EXISTS (SELECT 1 FROM media.lease_cameras lc JOIN media.leases l ON l.id = lc.lease_id
                             WHERE lc.camera_id = c.id
                               AND ((l.pinned AND l.ended_at IS NULL)
                                    OR coalesce(l.ended_at, l.expires_at) > now() - make_interval(secs => $1))) AS leased
               FROM media.cameras c
               JOIN devices.devices d ON d.id = c.device_id
               JOIN core.projects p ON p.id = c.project_id",
        )
        .bind(self.config.grace.as_secs_f64())
        .fetch_all(&self.db)
        .await?;
        let now = Instant::now();
        let mut per_device: HashMap<Uuid, (String, String, Vec<String>)> = HashMap::new();
        let changes: Vec<(Uuid, String, String, Vec<String>)> = {
            let mut live = self.live.write().expect("live lock");
            let ids: HashSet<Uuid> = rows.iter().map(|r| r.id).collect();
            live.wanted_since.retain(|id, _| ids.contains(id));
            for r in &rows {
                let entry = per_device
                    .entry(r.device_id)
                    .or_insert_with(|| (r.slug.clone(), r.hardware_id.clone(), Vec::new()));
                let wanted = r.always || r.leased;
                if wanted {
                    live.wanted_since.entry(r.id).or_insert(now);
                    entry.2.push(r.stream.clone());
                } else {
                    live.wanted_since.remove(&r.id);
                }
            }
            // Devices whose last camera was deleted are told to stop pushing too.
            let orphans: Vec<Uuid> = live
                .pushed
                .iter()
                .filter(|(d, list)| !list.is_empty() && !per_device.contains_key(d))
                .map(|(d, _)| *d)
                .collect();
            for d in orphans {
                per_device.insert(d, (String::new(), String::new(), Vec::new()));
            }
            per_device
                .into_iter()
                .filter_map(|(device, (slug, hw, mut streams))| {
                    streams.sort();
                    streams.dedup();
                    let before = live.pushed.get(&device);
                    (before != Some(&streams)).then_some((device, slug, hw, streams))
                })
                .collect()
        };
        for (device, mut slug, mut hw, streams) in changes {
            if hw.is_empty() {
                // A device without cameras now: look up where to send its empty list.
                let found: Option<(String, String)> = sqlx::query_as(
                    "SELECT p.slug, d.hardware_id FROM devices.devices d
                       JOIN core.projects p ON p.id = d.project_id WHERE d.id = $1",
                )
                .bind(device)
                .fetch_optional(&self.db)
                .await?;
                let Some(f) = found else {
                    self.live.write().expect("live lock").pushed.remove(&device);
                    continue;
                };
                (slug, hw) = f;
            }
            let mut set = serde_json::Map::new();
            set.insert("media.push".into(), serde_json::json!(streams));
            match self
                .realtime
                .patch_device_config(
                    &slug,
                    &hw,
                    PatchConfig {
                        set,
                        remove: vec![],
                    },
                    "floor media",
                )
                .await
            {
                Ok(_) => {
                    tracing::info!(project = %slug, device = %hw, ?streams, "media push list changed");
                    self.live
                        .write()
                        .expect("live lock")
                        .pushed
                        .insert(device, streams);
                }
                Err(e) => {
                    tracing::warn!(project = %slug, device = %hw, error = %e, "setting media.push failed")
                }
            }
        }
        Ok(())
    }

    /// MediaMTX records exactly the cameras marked `record`.
    async fn reconcile_recording(&self) -> anyhow::Result<()> {
        if !self.live.read().expect("live lock").reachable {
            return Ok(());
        }
        let want: Vec<(String, i32)> = sqlx::query_as(
            "SELECT p.slug || '/' || d.hardware_id || '/' || c.stream, c.record_days
               FROM media.cameras c
               JOIN devices.devices d ON d.id = c.device_id
               JOIN core.projects p ON p.id = c.project_id
              WHERE c.record",
        )
        .fetch_all(&self.db)
        .await?;
        let want_set: HashSet<String> = want.iter().map(|(p, _)| p.clone()).collect();
        let have: HashSet<String> = self
            .configured_paths()
            .await?
            .into_iter()
            .filter(|p| p != "all_others" && !p.starts_with('~'))
            .collect();
        for (path, days) in &want {
            // New, or its days changed: MediaMTX's own retention has to follow.
            let same = self.live.read().expect("live lock").recording.get(path) == Some(days);
            if !have.contains(path) || !same {
                self.record_path(path, *days).await?;
                tracing::info!(%path, days, "recording on");
            }
        }
        for path in have.difference(&want_set) {
            self.unconfigure_path(path).await?;
            tracing::info!(%path, "recording off");
        }
        self.live.write().expect("live lock").recording = want.into_iter().collect();
        Ok(())
    }

    pub(crate) fn status_of(&self, id: Uuid, path: &str) -> (floor::api::CameraStatus, PathStatus) {
        use floor::api::CameraStatus as S;
        let live = self.live.read().expect("live lock");
        let p = live.paths.get(path).cloned().unwrap_or_default();
        let status = if p.ready {
            match p.kbps {
                Some(k) if k < self.config.weak_kbps => S::Weak,
                _ => S::Live,
            }
        } else if let Some(since) = live.wanted_since.get(&id) {
            if since.elapsed() > OFFLINE_AFTER {
                S::Offline
            } else {
                S::Starting
            }
        } else {
            S::Idle
        };
        (status, p)
    }

    pub(crate) fn path_ready(&self, path: &str) -> bool {
        self.live
            .read()
            .expect("live lock")
            .paths
            .get(path)
            .is_some_and(|p| p.ready)
    }

    pub(crate) fn mediamtx_reachable(&self) -> bool {
        self.live.read().expect("live lock").reachable
    }
}
