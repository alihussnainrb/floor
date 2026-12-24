use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clock::{floor_now, floor_said};
use crate::connection::{self, Connection, Sink};
use crate::{Config, DeviceKey, Error, Result};

/// What Floor said about a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Waiting in quarantine for an operator.
    Pending,
    /// Let in: it can get tokens.
    Active,
    #[serde(other)]
    Other,
}

/// Floor's answer to a claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claim {
    pub device_id: String,
    pub status: Status,
    /// `3B:91:F0:…`: show it on the device (serial console, display) so an operator can check
    /// it before letting a device without a certificate in.
    pub key_fingerprint: String,
    /// The enrollment group that admitted it, if one did.
    #[serde(default)]
    pub group: Option<String>,
    /// The Auth organization (a customer, a site) it belongs to, by slug: set by the claim
    /// code it used, or by an operator. `None` on floord before 2026-12-19 too.
    #[serde(default)]
    pub org: Option<String>,
}

/// A device token: the MQTT password, and the bearer token for the product's device routes.
#[derive(Clone, Serialize, Deserialize)]
pub struct Token {
    pub access_token: String,
    pub token_type: String,
    /// Seconds (3600).
    pub expires_in: i64,
    /// `<project>:<hardware id>`.
    pub mqtt_username: String,
    /// `<project>/<hardware id>/#`: all the device may use.
    pub mqtt_topics: String,
    /// Where it may publish video.
    pub media_path: String,
    /// Unix seconds when it was issued (by this device's clock).
    #[serde(default)]
    pub issued_at: i64,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token")
            .field("mqtt_username", &self.mqtt_username)
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

impl Token {
    /// Unix seconds when it ends.
    pub fn expires_at(&self) -> i64 {
        self.issued_at + self.expires_in
    }
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// To reach Floor, and to get an answer from it. (Downloads take as long as they take.)
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(45);

struct Inner {
    config: Config,
    key: DeviceKey,
    http: reqwest::Client,
}

/// One device: its identity, and the HTTP half of the protocol.
///
/// ```no_run
/// # async fn run() -> floor_device::Result<()> {
/// use floor_device::{Config, Device, DeviceKey, Event};
///
/// let (key, _) = DeviceKey::load_or_create("/var/lib/floor/device.key")?;
/// let config = Config::new("https://sl.floor.example", "sl", "SL-GW-0142")
///     .claim_code("K4M7-77Q2-X9AB")
///     .kind("sl-gateway")
///     .firmware_version("3.0.11");
/// let device = Device::new(config, key)?;
/// device.claim().await?;
/// let mut conn = device.connect_when_approved().await?;
/// conn.telemetry(&serde_json::json!({ "temp_c": 21.5 })).await?;
/// while let Some(event) = conn.next().await {
///     if let Event::Command(cmd) = event {
///         cmd.ack(serde_json::json!({ "done": true })).await?;
///     }
/// }
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Device {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device")
            .field("project", &self.inner.config.project)
            .field("hardware_id", &self.inner.config.hardware_id)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct ApiError {
    error: ApiErrorDetail,
}

#[derive(Deserialize)]
struct ApiErrorDetail {
    code: String,
    message: String,
}

impl Device {
    pub fn new(config: Config, key: DeviceKey) -> Result<Self> {
        config.validate()?;
        // The roots MQTT goes by, not the device's own store: it may have none, or an old one. A
        // bad root certificate shows here, not at the first connection.
        let mut tls = (*crate::connection::tls_client(&config.root_certificates)?).clone();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        let http = reqwest::Client::builder()
            .user_agent(concat!("floor-device-rs/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .tls_backend_preconfigured(tls)
            .build()?;
        Ok(Self {
            inner: Arc::new(Inner { config, key, http }),
        })
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    pub fn key(&self) -> &DeviceKey {
        &self.inner.key
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    /// Claim the device: once, and again after a factory reset. Claiming again with the same
    /// key is harmless.
    pub async fn claim(&self) -> Result<Claim> {
        let c = &self.inner.config;
        let body = json!({
            "project": c.project,
            "hardware_id": c.hardware_id,
            "public_key": self.inner.key.public_jwk(),
            "claim_code": c.claim_code,
            "certificate_chain": c.certificate_chain,
            "kind": c.kind,
            "firmware_version": c.firmware_version,
        });
        let res = self
            .inner
            .http
            .post(format!("{}/v1/devices/claim", c.url))
            .timeout(ANSWER_TIMEOUT)
            .json(&body)
            .send()
            .await?;
        let status = res.status().as_u16();
        if res.status().is_success() {
            return Ok(res.json().await?);
        }
        let (code, message) = error_body(res).await;
        Err(match status {
            403 => Error::Refused(message),
            409 => Error::Conflict(message),
            _ => Error::Api {
                status,
                code,
                message,
            },
        })
    }

    /// Get a device token, good for an hour. [`Error::Pending`] means it's waiting for
    /// approval; [`Error::Revoked`] that it must claim again.
    pub async fn token(&self) -> Result<Token> {
        let signed_at = floor_now();
        let answer = self.ask_token(signed_at).await;
        // Refused, and by Floor's clock it was signed at the wrong time: once more, at the right
        // one.
        let now = floor_now();
        if matches!(answer, Err(Error::Unauthorized)) && (now - signed_at).abs() > 60 {
            tracing::warn!("this device's clock is wrong; going by Floor's");
            return self.ask_token(now).await;
        }
        answer
    }

    async fn ask_token(&self, now: i64) -> Result<Token> {
        let c = &self.inner.config;
        let asked_at = unix_now();
        let assertion = self.inner.key.assertion(
            &format!("{}/{}", c.project, c.hardware_id),
            &c.token_url(),
            now,
        );
        let res = self
            .inner
            .http
            .post(c.token_url())
            .timeout(ANSWER_TIMEOUT)
            .json(&json!({ "assertion": assertion, "firmware_version": c.firmware_version }))
            .send()
            .await?;
        if let Some(date) = res.headers().get("date").and_then(|d| d.to_str().ok()) {
            floor_said(date);
        }
        let status = res.status().as_u16();
        if res.status().is_success() {
            let mut token: Token = res.json().await?;
            token.issued_at = asked_at;
            return Ok(token);
        }
        let (code, message) = error_body(res).await;
        Err(match status {
            401 => Error::Unauthorized,
            403 if message.contains("waiting for approval") => Error::Pending,
            403 if message.contains("revoked") => Error::Revoked,
            // Any other 403 isn't Floor's: a captive portal or a proxy on the way. It passes.
            _ => Error::Api {
                status,
                code,
                message,
            },
        })
    }

    /// Get a token, waiting for approval if need be (asking again every
    /// [`Config::approval_retry`]).
    pub async fn token_when_approved(&self) -> Result<Token> {
        loop {
            match self.token().await {
                Err(Error::Pending) => {
                    tracing::info!(
                        device = %self.inner.config.hardware_id,
                        "waiting for approval"
                    );
                    tokio::time::sleep(self.inner.config.approval_retry).await;
                }
                other => return other,
            }
        }
    }

    /// Get a token and connect to MQTT. The connection renews the token five minutes before
    /// it ends, and connects again after a drop. Fails at once with [`Error::Pending`] while
    /// the device waits for approval.
    pub async fn connect(&self) -> Result<Connection> {
        let token = self.token().await?;
        connection::spawn_single(self.clone(), Some(token)).await
    }

    /// [`Device::connect`], waiting for approval first if need be.
    pub async fn connect_when_approved(&self) -> Result<Connection> {
        let token = self.token_when_approved().await?;
        connection::spawn_single(self.clone(), Some(token)).await
    }

    pub(crate) async fn spawn_into(&self, sink: Sink) -> Result<connection::Handle> {
        connection::spawn(self.clone(), None, sink).await
    }
}

async fn error_body(res: reqwest::Response) -> (String, String) {
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    match serde_json::from_str::<ApiError>(&text) {
        Ok(e) => (e.error.code, e.error.message),
        Err(_) => (
            status.as_str().to_owned(),
            if text.is_empty() {
                status.canonical_reason().unwrap_or("error").to_owned()
            } else {
                text
            },
        ),
    }
}
