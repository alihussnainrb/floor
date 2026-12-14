//! Floor notify module: one message API for four channels (email, SMS, push and WhatsApp),
//! templates in any language, and a message log.
//!
//! Each project sends through providers it adds (see [`providers`]): SMTP, Resend, Amazon SES or
//! Postmark for email; Twilio, Vonage or its own endpoint for SMS; Expo, Firebase or Apple for
//! push; WhatsApp numbers linked through the OpenWA service Floor runs (see [`whatsapp`]), whose
//! incoming images and documents are kept for the project (see [`media`]). Without an email provider a project gets Floor's built-in email (Floor's SMTP relay,
//! DKIM-signed by Floor per sending domain), a small monthly allowance for getting started.
//!
//! A product calls `POST /v1/projects/{slug}/messages`; Floor renders the template, queues the
//! message and a worker sends it through the main provider, then the backup, retrying transient
//! failures. Each status change reaches the product as a `message.status` webhook.

pub mod drivers;
pub mod email;
pub mod http;
pub mod media;
pub mod messages;
pub mod openwa;
pub mod providers;
pub mod push;
pub mod templates;
pub mod whatsapp;

use std::sync::Arc;
use std::time::Duration;

use floor_core::SecretBox;
use floor_webhooks::WebhooksState;
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use sqlx::PgPool;
use tokio::sync::Notify;

pub use media::MediaLimits;
pub use push::PushConfig;
pub use whatsapp::WhatsappConfig;

/// How floord reaches its SMTP relay, Floor's own and the built-in email's.
#[derive(Debug, Clone)]
pub struct EmailConfig {
    /// `smtps://user:pass@host:465`, `smtp://user:pass@host:587?tls=required`, or for
    /// development `smtp://127.0.0.1:1025` (Mailpit). None turns Floor's own email off.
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
    /// Emails a month each project may send through the relay before it adds a provider of its
    /// own; 0 makes projects bring their own.
    pub builtin_monthly: i64,
}

impl Default for EmailConfig {
    fn default() -> Self {
        Self {
            smtp_url: None,
            relay: String::new(),
            enforce_dns: false,
            spf_include: None,
            dmarc_rua: None,
            builtin_monthly: 1000,
        }
    }
}

#[derive(Clone)]
pub struct NotifyState {
    pub db: PgPool,
    pub secrets: SecretBox,
    pub email: Arc<EmailConfig>,
    mailer: Option<AsyncSmtpTransport<Tokio1Executor>>,
    webhooks: Option<WebhooksState>,
    /// Floor's own Expo access, for projects without an Expo provider.
    push: Option<Arc<push::Push>>,
    /// The OpenWA service projects' WhatsApp numbers are linked through.
    whatsapp: Option<Arc<whatsapp::Whatsapp>>,
    /// How large an incoming file may be, and how long it's kept.
    pub media: MediaLimits,
    /// Providers' APIs, at fixed public hosts.
    http: reqwest::Client,
    /// Projects' own endpoints: public addresses only, unless `allow_private`.
    hook_http: reqwest::Client,
    allow_private: bool,
    tokens: Arc<drivers::Tokens>,
    /// Wake the email and SMS sender, and the push sender, when messages are queued.
    wake: Arc<Notify>,
    push_wake: Arc<Notify>,
    wa_wake: Arc<Notify>,
}

impl NotifyState {
    pub fn new(db: PgPool, secrets: SecretBox, email: EmailConfig) -> anyhow::Result<Self> {
        let mailer = match &email.smtp_url {
            Some(url) => Some(AsyncSmtpTransport::<Tokio1Executor>::from_url(url)?.build()),
            None => None,
        };
        let client = || {
            reqwest::Client::builder()
                .user_agent("Floor/1")
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
        };
        Ok(Self {
            db,
            secrets,
            email: Arc::new(email),
            mailer,
            webhooks: None,
            push: None,
            whatsapp: None,
            media: MediaLimits::default(),
            http: client().build()?,
            hook_http: client()
                .dns_resolver(Arc::new(floor_core::net::PublicResolver))
                .build()?,
            allow_private: false,
            tokens: drivers::new_tokens(),
            wake: Arc::default(),
            push_wake: Arc::default(),
            wa_wake: Arc::default(),
        })
    }

    /// Let projects' SMTP servers and endpoints be on private networks (development).
    pub fn allowing_private_endpoints(mut self) -> anyhow::Result<Self> {
        self.allow_private = true;
        self.hook_http = reqwest::Client::builder()
            .user_agent("Floor/1")
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(self)
    }

    /// Floor's own Expo access, for projects that haven't added an Expo provider.
    pub fn with_push(mut self, cfg: PushConfig) -> anyhow::Result<Self> {
        self.push = Some(Arc::new(push::Push::new(cfg)?));
        Ok(self)
    }

    /// WhatsApp numbers through Floor's OpenWA service.
    pub fn with_whatsapp(mut self, cfg: WhatsappConfig) -> anyhow::Result<Self> {
        self.whatsapp = Some(Arc::new(whatsapp::Whatsapp::new(cfg)?));
        Ok(self)
    }

    /// How large an incoming file Floor keeps (default 16 MiB), and for how many days (30).
    pub fn with_media_limits(mut self, limits: MediaLimits) -> Self {
        self.media = limits;
        self
    }

    /// Whether WhatsApp is on (floord has `[notify.whatsapp]`).
    pub fn whatsapp_on(&self) -> bool {
        self.whatsapp.is_some()
    }

    /// Tell products about status changes (`message.status`).
    pub fn with_webhooks(mut self, webhooks: WebhooksState) -> Self {
        self.webhooks = Some(webhooks);
        self
    }

    pub fn spawn_workers(&self) {
        if self.mailer.is_none() {
            tracing::info!(
                "notify.smtp_url not set: Floor's own email and the built-in email are off"
            );
        }
        messages::spawn(self.clone());
        email::spawn_checks(self.clone());
        push::spawn(self.clone());
        whatsapp::spawn(self.clone());
    }
}
