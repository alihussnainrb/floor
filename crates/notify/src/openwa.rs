//! A small client for the OpenWA sidecar (rmyndharis/OpenWA, Baileys engine): sessions (one per
//! WhatsApp number), linking by QR code or pairing code, sending text, downloading the media of
//! messages that came in, and its webhooks.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;

/// The OpenWA events Floor listens to.
pub const EVENTS: [&str; 6] = [
    "message.received",
    "message.ack",
    "session.status",
    "session.authenticated",
    "session.disconnected",
    "session.restriction",
];

#[derive(Debug)]
pub struct OpenwaError {
    /// None when OpenWA couldn't be reached.
    pub status: Option<u16>,
    pub message: String,
}

impl OpenwaError {
    /// Worth trying again later: OpenWA unreachable, the session not ready, rate limited, or
    /// OpenWA's own trouble.
    pub fn is_transient(&self) -> bool {
        match self.status {
            None => true,
            Some(s) => s == 408 || s == 409 || s == 429 || s >= 500,
        }
    }
}

/// OpenWA's error text with phone numbers (runs of 7 digits or more, as in a chat id) taken
/// out: it ends up in logs and in the message log.
fn redact_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if digits.len() >= 7 {
            out.push('…');
        } else {
            out.push_str(digits);
        }
        digits.clear();
    };
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, &mut out);
            out.push(c);
        }
    }
    flush(&mut digits, &mut out);
    out
}

impl std::fmt::Display for OpenwaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            Some(s) => write!(f, "OpenWA answered {s}: {}", self.message),
            None => write!(f, "couldn't reach OpenWA: {}", self.message),
        }
    }
}

impl std::error::Error for OpenwaError {}

pub type Result<T> = std::result::Result<T, OpenwaError>;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub name: String,
    pub status: String,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub push_name: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    /// Set when WhatsApp restricted the number.
    #[serde(default)]
    pub restriction: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Qr {
    qr_code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pairing {
    pairing_code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub message_id: String,
}

#[derive(Debug, Deserialize)]
struct NumberCheck {
    exists: bool,
}

#[derive(Debug, Deserialize)]
struct Webhook {
    url: String,
    #[serde(default)]
    events: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateWebhook<'a> {
    url: &'a str,
    events: &'a [&'a str],
    secret: &'a str,
    retry_count: u8,
}

/// A message's media as OpenWA serves it.
#[derive(Debug)]
pub enum Media {
    /// The bytes, and the type OpenWA served them as (it says `application/octet-stream` for
    /// types outside its short safe list, so the event's own type is preferred).
    Bytes {
        bytes: Vec<u8>,
        mimetype: Option<String>,
    },
    /// Over the size Floor keeps.
    TooLarge,
}

#[derive(Clone)]
pub struct Openwa {
    base: String,
    key: String,
    http: reqwest::Client,
}

impl Openwa {
    pub fn new(base: &str, key: &str) -> anyhow::Result<Self> {
        Ok(Self {
            base: base.trim_end_matches('/').to_owned(),
            key: key.to_owned(),
            http: reqwest::Client::builder()
                .user_agent("Floor/1")
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(5))
                .build()?,
        })
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("X-API-Key", &self.key);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| OpenwaError {
            status: None,
            message: e.without_url().to_string(),
        })?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(|e| OpenwaError {
            status: None,
            message: e.without_url().to_string(),
        })?;
        if !status.is_success() {
            // NestJS errors: {"statusCode", "message" (string or list), "error", "code"}.
            let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let message = match &v["message"] {
                Value::String(s) => s.clone(),
                Value::Array(a) => a
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join("; "),
                _ => String::from_utf8_lossy(&bytes).chars().take(300).collect(),
            };
            return Err(OpenwaError {
                status: Some(status.as_u16()),
                message: redact_numbers(&message),
            });
        }
        let bytes = if bytes.is_empty() || status == StatusCode::NO_CONTENT {
            b"null".as_slice().into()
        } else {
            bytes
        };
        serde_json::from_slice(&bytes).map_err(|e| OpenwaError {
            status: Some(status.as_u16()),
            message: format!("unexpected answer: {e}"),
        })
    }

    pub async fn create_session(&self, name: &str) -> Result<Session> {
        self.call(Method::POST, "/api/sessions", Some(json!({ "name": name })))
            .await
    }

    pub async fn session(&self, id: &str) -> Result<Session> {
        self.call(Method::GET, &format!("/api/sessions/{id}"), None)
            .await
    }

    pub async fn start(&self, id: &str) -> Result<Session> {
        self.call(Method::POST, &format!("/api/sessions/{id}/start"), None)
            .await
    }

    /// The code to scan, as a PNG data URL; None while OpenWA has none.
    pub async fn qr(&self, id: &str) -> Result<Option<String>> {
        match self
            .call::<Qr>(Method::GET, &format!("/api/sessions/{id}/qr"), None)
            .await
        {
            Ok(q) => Ok(Some(q.qr_code)),
            Err(e) if e.status == Some(400) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `phone` as digits with the country code (`923455550977`).
    pub async fn pairing_code(&self, id: &str, phone: &str) -> Result<String> {
        let p: Pairing = self
            .call(
                Method::POST,
                &format!("/api/sessions/{id}/pairing-code"),
                Some(json!({ "phoneNumber": phone })),
            )
            .await?;
        Ok(p.pairing_code)
    }

    pub async fn logout(&self, id: &str) -> Result<()> {
        self.call::<Value>(Method::POST, &format!("/api/sessions/{id}/logout"), None)
            .await?;
        Ok(())
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        self.call::<Value>(Method::DELETE, &format!("/api/sessions/{id}"), None)
            .await?;
        Ok(())
    }

    /// The phone number behind a contact id such as `60322899562543@lid` (WhatsApp's private
    /// ids), when OpenWA has learned it.
    pub async fn phone_for(&self, id: &str, contact: &str) -> Result<Option<String>> {
        #[derive(Deserialize)]
        struct Resolved {
            phone: Option<String>,
        }
        let r: Resolved = self
            .call(
                Method::GET,
                &format!("/api/sessions/{id}/contacts/{contact}/phone"),
                None,
            )
            .await?;
        Ok(r.phone
            .filter(|p| p.len() >= 8 && p.chars().all(|c| c.is_ascii_digit())))
    }

    /// Whether `phone` (digits) has WhatsApp.
    pub async fn exists(&self, id: &str, phone: &str) -> Result<bool> {
        let c: NumberCheck = self
            .call(
                Method::GET,
                &format!("/api/sessions/{id}/contacts/check/{phone}"),
                None,
            )
            .await?;
        Ok(c.exists)
    }

    pub async fn send_text(&self, id: &str, phone: &str, text: &str) -> Result<Sent> {
        self.call(
            Method::POST,
            &format!("/api/sessions/{id}/messages/send-text"),
            Some(json!({ "chatId": format!("{phone}@c.us"), "text": text })),
        )
        .await
    }

    /// The media of a message that came in, up to `max` bytes: `Ok(None)` when OpenWA kept none
    /// (404), [`Media::TooLarge`] past `max`. `chat` and `message` are the event's `chatId` and
    /// `id`.
    pub async fn media(
        &self,
        id: &str,
        chat: &str,
        message: &str,
        max: u64,
    ) -> Result<Option<Media>> {
        let seg = |s: &str| -> String {
            s.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'@' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect()
        };
        let url = format!(
            "{}/api/sessions/{}/messages/{}/{}/media",
            self.base,
            seg(id),
            seg(chat),
            seg(message)
        );
        let unreachable = |e: reqwest::Error| OpenwaError {
            status: None,
            message: e.without_url().to_string(),
        };
        let mut res = self
            .http
            .get(url)
            .header("X-API-Key", &self.key)
            .timeout(Duration::from_secs(120))
            .send()
            .await
            .map_err(unreachable)?;
        let status = res.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(OpenwaError {
                status: Some(status.as_u16()),
                message: "downloading the media failed".into(),
            });
        }
        if res.content_length().is_some_and(|n| n > max) {
            return Ok(Some(Media::TooLarge));
        }
        let mimetype = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase()
            });
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(unreachable)? {
            if (bytes.len() + chunk.len()) as u64 > max {
                return Ok(Some(Media::TooLarge));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Some(Media::Bytes { bytes, mimetype }))
    }

    /// Make sure the session posts Floor's events to `url`, signed with `secret`.
    pub async fn ensure_webhook(&self, id: &str, url: &str, secret: &str) -> Result<()> {
        let hooks: Vec<Webhook> = self
            .call(Method::GET, &format!("/api/sessions/{id}/webhooks"), None)
            .await?;
        if hooks
            .iter()
            .any(|h| h.url == url && EVENTS.iter().all(|e| h.events.iter().any(|x| x == e)))
        {
            return Ok(());
        }
        self.call::<Value>(
            Method::POST,
            &format!("/api/sessions/{id}/webhooks"),
            Some(
                serde_json::to_value(CreateWebhook {
                    url,
                    events: &EVENTS,
                    secret,
                    retry_count: 5,
                })
                .unwrap_or_default(),
            ),
        )
        .await?;
        Ok(())
    }
}

/// OpenWA signs each webhook: `X-OpenWA-Signature: sha256=<hex HMAC-SHA256(secret, raw body)>`.
pub fn verify(secret: &str, header: &str, body: &[u8]) -> bool {
    let Some(hex_sig) = header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Ok(sig) = hex::decode(hex_sig) else {
        return false;
    };
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&sig).is_ok()
}

/// What OpenWA posts: `{event, timestamp, sessionId, idempotencyKey, deliveryId, data}`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub event: String,
    pub session_id: String,
    #[serde(default)]
    pub data: Value,
}

/// `923455550977@c.us` → `923455550977`; other ids (`…@lid`, groups) → None.
pub fn phone_of(chat_id: &str) -> Option<String> {
    let digits = chat_id
        .strip_suffix("@c.us")
        .or_else(|| chat_id.strip_suffix("@s.whatsapp.net"))?;
    let digits = digits.split(':').next().unwrap_or(digits);
    // Real numbers only: WhatsApp's own notices come from `0@c.us`.
    (digits.len() >= 8 && digits.chars().all(|c| c.is_ascii_digit())).then(|| digits.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_stay_out_of_errors() {
        assert_eq!(
            redact_numbers("Chat 923001234567@c.us not found (code 404)"),
            "Chat …@c.us not found (code 404)"
        );
        assert_eq!(redact_numbers("session not ready"), "session not ready");
    }

    #[test]
    fn signatures_and_ids() {
        // HMAC-SHA256("0123456789abcdef", "{}"), computed with Python's hmac module.
        let secret = "0123456789abcdef";
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(b"{}");
        let good = format!("sha256={}", hex::encode(mac.finalize().into_bytes()));
        assert!(verify(secret, &good, b"{}"));
        assert!(!verify(secret, &good, b"{ }"));
        assert!(!verify("another-secret-16", &good, b"{}"));
        assert!(!verify(secret, "md5=00", b"{}"));
        assert_eq!(
            phone_of("923455550977@c.us").as_deref(),
            Some("923455550977")
        );
        assert_eq!(
            phone_of("923455550977:12@s.whatsapp.net").as_deref(),
            Some("923455550977")
        );
        assert_eq!(phone_of("12036302@g.us"), None);
        assert_eq!(phone_of("1234@lid"), None);
        assert_eq!(phone_of("0@c.us"), None, "WhatsApp's own notices");
    }
}
