//! Ops: the audit log of every change made through the API, logs and metrics read from
//! VictoriaLogs and VictoriaMetrics, alert rules over those metrics, and shipping floord's own
//! logs (and workers') to VictoriaLogs.

pub mod alerts;
pub mod audit;
pub mod http;
pub mod journal;
pub mod logs;
pub mod metrics;
pub mod ship;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use sqlx::PgPool;

#[derive(Debug, Clone, Default)]
pub struct OpsConfig {
    /// `http://127.0.0.1:8428`
    pub victoriametrics_url: Option<String>,
    /// `http://127.0.0.1:9428`
    pub victorialogs_url: Option<String>,
    /// Linked from the console.
    pub grafana_url: Option<String>,
    pub alerts: AlertsConfig,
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
    http: reqwest::Client,
    notify: Option<floor_notify::NotifyState>,
    webhooks: Option<floor_webhooks::WebhooksState>,
    /// VictoriaMetrics answered the last alert evaluation.
    metrics_ok: Arc<AtomicBool>,
}

impl OpsState {
    pub fn new(db: PgPool, config: OpsConfig) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("Floor-Ops/1")
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(3))
            .build()?;
        Ok(Self {
            db,
            config: Arc::new(config),
            http,
            notify: None,
            webhooks: None,
            metrics_ok: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn with_notify(mut self, notify: floor_notify::NotifyState) -> Self {
        self.notify = Some(notify);
        self
    }

    pub fn with_webhooks(mut self, webhooks: floor_webhooks::WebhooksState) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    /// The alert evaluator and the audit log's pruning.
    pub fn spawn_workers(&self) {
        alerts::spawn(self.clone());
        audit::spawn_prune(self.db.clone());
    }
}
