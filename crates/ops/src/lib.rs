//! Ops: the audit log of every change made through the API, metrics floord samples and keeps
//! itself (with PromQL over them), logs read from the system journal, and alert rules over the
//! metrics. Nothing else runs for it: no metrics or log server, no exporter, no log agent.

pub mod alerts;
pub mod audit;
pub mod host;
pub mod http;
pub mod journal;
pub mod logs;
pub mod metrics;
pub mod promql;
pub mod rules;
pub mod tsdb;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use sqlx::PgPool;

#[derive(Debug, Clone)]
pub struct OpsConfig {
    /// Days of metrics kept (default 7).
    pub metrics_days: i32,
    pub alerts: AlertsConfig,
}

impl Default for OpsConfig {
    fn default() -> Self {
        Self {
            metrics_days: 7,
            alerts: AlertsConfig::default(),
        }
    }
}

/// Who ops alerts go to.
#[derive(Debug, Clone, Default)]
pub struct AlertsConfig {
    /// The project whose senders send ops alerts (its WhatsApp numbers and email senders).
    pub project: Option<String>,
    /// WhatsApp numbers, e.g. `+923335550188`.
    pub whatsapp_to: Vec<String>,
    pub email_to: Vec<String>,
    /// Email only critical alerts (WhatsApp gets both).
    pub email_critical_only: bool,
    /// How often rules are evaluated.
    pub every: Duration,
}

#[derive(Clone)]
pub struct OpsState {
    pub db: PgPool,
    pub config: Arc<OpsConfig>,
    pub tsdb: Arc<tsdb::Tsdb>,
    notify: Option<floor_notify::NotifyState>,
    webhooks: Option<floor_webhooks::WebhooksState>,
    /// The metrics could be read at the last alert evaluation.
    metrics_ok: Arc<AtomicBool>,
    /// Device rules loaded and each (rule, device) pair's state.
    pub rules: Arc<rules::Engine>,
    telemetry: Option<floor_devices::telemetry::Telemetry>,
}

impl OpsState {
    pub fn new(db: PgPool, config: OpsConfig) -> anyhow::Result<Self> {
        Ok(Self {
            tsdb: Arc::new(tsdb::Tsdb::new(db.clone(), config.metrics_days)),
            db,
            config: Arc::new(config),
            notify: None,
            webhooks: None,
            metrics_ok: Arc::new(AtomicBool::new(false)),
            rules: Arc::default(),
            telemetry: None,
        })
    }

    pub fn with_notify(mut self, notify: floor_notify::NotifyState) -> Self {
        self.notify = Some(notify);
        self
    }

    /// Run device rules on this telemetry.
    pub fn with_telemetry(mut self, telemetry: floor_devices::telemetry::Telemetry) -> Self {
        self.telemetry = Some(telemetry);
        self
    }

    pub fn with_webhooks(mut self, webhooks: floor_webhooks::WebhooksState) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    /// The alert evaluator, and pruning the audit log and old metrics.
    pub fn spawn_workers(&self) {
        alerts::spawn(self.clone());
        audit::spawn_prune(self.db.clone());
        self.tsdb.spawn_prune();
        if let Some(t) = &self.telemetry {
            rules::spawn(self.clone(), t.clone());
        }
    }

    /// Write one sampling: floord's own metrics (Prometheus text), and the machine's.
    pub async fn record_metrics(&self, exposition: &str) -> floor_core::Result<()> {
        let mut points = tsdb::parse_exposition(exposition);
        points.extend(host::collect());
        self.tsdb
            .record(time::OffsetDateTime::now_utc(), points)
            .await
    }
}
