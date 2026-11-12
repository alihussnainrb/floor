//! Floor notify module: one message API for every channel, templates in English and Urdu, and
//! a message log. Email goes through an SMTP relay (any provider: SES, Brevo, Zoho, …) and is
//! DKIM-signed by Floor per sending domain; WhatsApp (OpenWA) joins in Phase 4c.
//!
//! A product calls `POST /v1/projects/{slug}/messages`; Floor renders the template, queues the
//! message and a worker sends it, retrying transient failures. Each status change reaches the
//! product as a `message.status` webhook.

pub mod email;
pub mod http;
pub mod messages;
pub mod openwa;
pub mod push;
pub mod templates;
pub mod whatsapp;

use std::sync::Arc;

use floor_core::SecretBox;
use floor_webhooks::WebhooksState;
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use sqlx::PgPool;
use tokio::sync::Notify;

pub use push::PushConfig;
pub use whatsapp::WhatsappConfig;

/// How floord reaches its SMTP relay.
#[derive(Debug, Clone, Default)]
pub struct EmailConfig {
    /// `smtps://user:pass@host:465`, `smtp://user:pass@host:587?tls=required`, or for
    /// development `smtp://127.0.0.1:1025` (Mailpit). None turns email off.
    pub smtp_url: Option<String>,
    /// How the relay is described in the console, e.g. `Amazon SES · ap-southeast-1`.
    pub relay: String,
    /// Hold mail from domains whose SPF or DKIM don't pass. Off in development, where test
    /// domains have no DNS.
    pub enforce_dns: bool,
    /// The relay's SPF include (`amazonses.com`), for the record Floor asks domains to publish.
    pub spf_include: Option<String>,
    /// Where DMARC reports go, for the suggested DMARC record.
    pub dmarc_rua: Option<String>,
}

#[derive(Clone)]
pub struct NotifyState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub email: Arc<EmailConfig>,
    mailer: Option<AsyncSmtpTransport<Tokio1Executor>>,
    webhooks: Option<WebhooksState>,
    /// OpenWA, when WhatsApp is configured.
    whatsapp: Option<Arc<whatsapp::Whatsapp>>,
    /// Expo, when push is configured.
    push: Option<Arc<push::Push>>,
    /// Wake the email and WhatsApp senders when messages are queued.
    wake: Arc<Notify>,
    wa_wake: Arc<Notify>,
    push_wake: Arc<Notify>,
}

impl NotifyState {
    pub fn new(
        db: PgPool,
        secrets: SecretBox,
        email: EmailConfig,
        whatsapp: Option<WhatsappConfig>,
    ) -> anyhow::Result<Self> {
        let mailer = match &email.smtp_url {
            Some(url) => Some(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.build()),
            None => None,
        };
        Ok(Self {
            db,
            secrets,
            email: Arc::new(email),
            mailer,
            webhooks: None,
            whatsapp: whatsapp
                .map(whatsapp::Whatsapp::new)
                .transpose()?
                .map(Arc::new),
            wake: Arc::default(),
            wa_wake: Arc::default(),
            push: None,
            push_wake: Arc::default(),
        })
    }

    /// Send push notifications through Expo.
    pub fn with_push(mut self, cfg: PushConfig) -> anyhow::Result<Self> {
        self.push = Some(Arc::new(push::Push::new(cfg)?));
        Ok(self)
    }

    /// Tell products about status changes (`message.status`).
    pub fn with_webhooks(mut self, webhooks: WebhooksState) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    pub fn spawn_workers(&self) {
        if self.mailer.is_none() {
            tracing::info!("notify.smtp_url not set: email is off (messages stay queued)");
        }
        messages::spawn(self.clone());
        email::spawn_checks(self.clone());
        whatsapp::spawn(self.clone());
        push::spawn(self.clone());
    }
}
