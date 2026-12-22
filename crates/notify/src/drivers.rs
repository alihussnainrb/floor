//! Talking to providers: each kind's send, and a look at whether Floor can use it.
//!
//! A send answers [`Accepted`] or a [`Failure`] that says whether another try (or the backup)
//! could work: `Transient` for the provider being unreachable, busy or refusing its credentials;
//! `Permanent` for the message itself; `Bounce` for an address that doesn't take mail; `Gone`
//! for a push token whose app is no longer on the device.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::ProviderKind;
use floor_core::{Error, Result};
use hmac::{Hmac, KeyInit, Mac};
use lettre::AsyncTransport;
use lettre::message::{Mailbox, MultiPart, header};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, Tokio1Executor};
use rand_core::RngCore;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;
use crate::providers::Provider;

#[derive(Debug, Clone)]
pub(crate) enum Failure {
    Transient(String),
    Permanent(String),
    Bounce(String),
    Gone(String),
}

impl Failure {
    pub fn why(&self) -> &str {
        match self {
            Self::Transient(w) | Self::Permanent(w) | Self::Bounce(w) | Self::Gone(w) => w,
        }
    }
}

pub(crate) struct Accepted {
    /// The provider's id for the message.
    pub reference: Option<String>,
    /// What the provider said, for the message's history.
    pub note: String,
}

type Sent = std::result::Result<Accepted, Failure>;

/// Access tokens Floor got for providers (Firebase's OAuth token, Apple's JWT), by provider.
#[derive(Default)]
pub(crate) struct Tokens(Mutex<HashMap<Uuid, (String, Instant)>>);

impl Tokens {
    fn get(&self, id: Uuid) -> Option<String> {
        let g = self.0.lock().ok()?;
        g.get(&id)
            .filter(|(_, until)| *until > Instant::now())
            .map(|(t, _)| t.clone())
    }

    fn put(&self, id: Uuid, token: String, valid: Duration) {
        if let Ok(mut g) = self.0.lock() {
            g.insert(id, (token, Instant::now() + valid));
        }
    }
}

/// Drop what was cached for a provider that changed or went.
pub(crate) fn forget(s: &NotifyState, id: Uuid) {
    if let Ok(mut g) = s.tokens.0.lock() {
        g.remove(&id);
    }
}

pub(crate) fn new_tokens() -> Arc<Tokens> {
    Arc::default()
}

/// `+` and 8 to 15 digits, from a number written with spaces, dashes or brackets.
pub fn phone(raw: &str) -> Result<String> {
    let t = raw.trim();
    let international = t.starts_with('+') || t.starts_with("00");
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    let digits = digits
        .strip_prefix("00")
        .filter(|_| !t.starts_with('+'))
        .map_or(digits.clone(), str::to_owned);
    let only_number_chars = t
        .chars()
        .all(|c| c.is_ascii_digit() || " +-().".contains(c));
    if international && only_number_chars && (8..=15).contains(&digits.len()) {
        Ok(format!("+{digits}"))
    } else {
        Err(Error::invalid(format!(
            "{raw:?} isn't a phone number in international form, like +44 7700 900123"
        )))
    }
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand_core::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn now_unix() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// The most of a provider's answer that's read. Real ones are a few hundred bytes.
const MAX_ANSWER: usize = 256 * 1024;

/// Reading a provider's answer: 2xx is taken, 429 and 5xx are worth another try, and so are 401
/// and 403 (the credentials may be fixed meanwhile, and the backup may work); other 4xx are the
/// message's own fault.
async fn answer(
    who: &str,
    res: std::result::Result<reqwest::Response, reqwest::Error>,
    error_of: impl Fn(&Value) -> Option<String>,
) -> std::result::Result<Value, Failure> {
    let res =
        res.map_err(|e| Failure::Transient(format!("couldn't reach {who}: {}", chain(&e))))?;
    let status = res.status();
    // The provider may be the project's own server.
    let body = floor_core::net::text_up_to(res, MAX_ANSWER).await;
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(v);
    }
    let why = error_of(&v)
        .filter(|w| !w.is_empty())
        .unwrap_or_else(|| body.chars().take(200).collect());
    let why = format!("{who} answered {}: {why}", status.as_u16());
    Err(
        if status.as_u16() == 429
            || status.is_server_error()
            || [401, 403].contains(&status.as_u16())
        {
            Failure::Transient(why)
        } else {
            Failure::Permanent(why)
        },
    )
}

fn chain(e: &dyn std::error::Error) -> String {
    let mut why = e.to_string();
    let mut src = e.source();
    while let Some(inner) = src {
        why.push_str(": ");
        why.push_str(&inner.to_string());
        src = inner.source();
    }
    why
}

// --- email -----------------------------------------------------------------------------------

pub(crate) struct Email<'a> {
    pub id: Uuid,
    pub from: &'a str,
    pub from_name: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub html: Option<&'a str>,
}

fn mailbox(name: &str, address: &str) -> String {
    if name.is_empty() {
        address.to_owned()
    } else {
        // Quote the name; a quote or backslash in it is escaped.
        format!(
            "\"{}\" <{address}>",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

pub(crate) async fn send_email(s: &NotifyState, p: &Provider, m: &Email<'_>) -> Sent {
    let reply_to = p.s("reply_to");
    match p.kind {
        ProviderKind::Resend => {
            let mut body = json!({
                "from": mailbox(m.from_name, m.from), "to": [m.to], "subject": m.subject,
                "text": m.text,
            });
            if let Some(h) = m.html {
                body["html"] = json!(h);
            }
            if !reply_to.is_empty() {
                body["reply_to"] = json!(reply_to);
            }
            let res = s
                .http
                .post("https://api.resend.com/emails")
                .bearer_auth(p.secret("api_key"))
                .header("idempotency-key", m.id.to_string())
                .json(&body)
                .send()
                .await;
            let v = answer("Resend", res, |v| v["message"].as_str().map(str::to_owned)).await?;
            let id = v["id"].as_str().map(str::to_owned);
            Ok(Accepted {
                note: format!("Resend took it ({})", id.as_deref().unwrap_or("no id")),
                reference: id,
            })
        }
        ProviderKind::Postmark => {
            let mut body = json!({
                "From": mailbox(m.from_name, m.from), "To": m.to, "Subject": m.subject,
                "TextBody": m.text,
            });
            if let Some(h) = m.html {
                body["HtmlBody"] = json!(h);
            }
            if !reply_to.is_empty() {
                body["ReplyTo"] = json!(reply_to);
            }
            let stream = p.s("message_stream");
            if !stream.is_empty() {
                body["MessageStream"] = json!(stream);
            }
            let res = s
                .http
                .post("https://api.postmarkapp.com/email")
                .header("accept", "application/json")
                .header("x-postmark-server-token", p.secret("server_token"))
                .json(&body)
                .send()
                .await;
            match answer("Postmark", res, |v| {
                v["Message"].as_str().map(str::to_owned)
            })
            .await
            {
                Ok(v) => {
                    let id = v["MessageID"].as_str().map(str::to_owned);
                    Ok(Accepted {
                        note: format!("Postmark took it ({})", id.as_deref().unwrap_or("no id")),
                        reference: id,
                    })
                }
                // 406: the address bounced or complained before; Postmark won't send to it.
                Err(Failure::Permanent(why)) if why.contains("inactive") => {
                    Err(Failure::Bounce(why))
                }
                Err(f) => Err(f),
            }
        }
        ProviderKind::Ses => {
            let mut simple = json!({
                "Subject": {"Data": m.subject, "Charset": "UTF-8"},
                "Body": {"Text": {"Data": m.text, "Charset": "UTF-8"}},
            });
            if let Some(h) = m.html {
                simple["Body"]["Html"] = json!({"Data": h, "Charset": "UTF-8"});
            }
            let mut body = json!({
                "FromEmailAddress": mailbox(m.from_name, m.from),
                "Destination": {"ToAddresses": [m.to]},
                "Content": {"Simple": simple},
            });
            if !reply_to.is_empty() {
                body["ReplyToAddresses"] = json!([reply_to]);
            }
            let set = p.s("configuration_set");
            if !set.is_empty() {
                body["ConfigurationSetName"] = json!(set);
            }
            let v = ses(s, p, "POST", "/v2/email/outbound-emails", &body.to_string()).await?;
            let id = v["MessageId"].as_str().map(str::to_owned);
            Ok(Accepted {
                note: format!("Amazon SES took it ({})", id.as_deref().unwrap_or("no id")),
                reference: id,
            })
        }
        ProviderKind::Smtp => smtp_send(s, p, m).await,
        other => Err(Failure::Permanent(format!(
            "{} doesn't send email",
            crate::providers::display(other)
        ))),
    }
}

/// A signed request to Amazon SES (API v2, Signature Version 4).
async fn ses(
    s: &NotifyState,
    p: &Provider,
    method: &str,
    path: &str,
    body: &str,
) -> std::result::Result<Value, Failure> {
    let region = p.s("region");
    let host = format!("email.{region}.amazonaws.com");
    let now = OffsetDateTime::now_utc();
    let headers = sigv4(&SigV4 {
        method,
        host: &host,
        path,
        region: &region,
        service: "ses",
        access_key: &p.s("access_key_id"),
        secret_key: &p.secret("secret_access_key"),
        body,
        now,
    });
    let mut req = s
        .http
        .request(
            method.parse().unwrap_or(reqwest::Method::POST),
            format!("https://{host}{path}"),
        )
        .header("content-type", "application/json")
        .body(body.to_owned());
    for (k, v) in headers {
        req = req.header(k, v);
    }
    answer("Amazon SES", req.send().await, |v| {
        v["message"]
            .as_str()
            .or_else(|| v["Message"].as_str())
            .map(str::to_owned)
    })
    .await
}

struct SigV4<'a> {
    method: &'a str,
    host: &'a str,
    path: &'a str,
    region: &'a str,
    service: &'a str,
    access_key: &'a str,
    secret_key: &'a str,
    body: &'a str,
    now: OffsetDateTime,
}

/// The `x-amz-date` and `authorization` headers for a JSON request without a query string.
fn sigv4(r: &SigV4<'_>) -> Vec<(&'static str, String)> {
    let date = r
        .now
        .format(time::macros::format_description!("[year][month][day]"))
        .unwrap_or_default();
    let stamp = r
        .now
        .format(time::macros::format_description!(
            "[year][month][day]T[hour][minute][second]Z"
        ))
        .unwrap_or_default();
    let payload = hex::encode(Sha256::digest(r.body.as_bytes()));
    let canonical = format!(
        "{}\n{}\n\ncontent-type:application/json\nhost:{}\nx-amz-date:{stamp}\n\ncontent-type;host;x-amz-date\n{payload}",
        r.method, r.path, r.host
    );
    let scope = format!("{date}/{}/{}/aws4_request", r.region, r.service);
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical.as_bytes()))
    );
    let k_date = hmac_sha256(format!("AWS4{}", r.secret_key).as_bytes(), date.as_bytes());
    let k_region = hmac_sha256(&k_date, r.region.as_bytes());
    let k_service = hmac_sha256(&k_region, r.service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, to_sign.as_bytes()));
    vec![
        ("x-amz-date", stamp),
        (
            "authorization",
            format!(
                "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=content-type;host;x-amz-date, Signature={signature}",
                r.access_key
            ),
        ),
    ]
}

/// The provider's SMTP server, after checking it isn't on floord's own network.
async fn smtp_transport(
    s: &NotifyState,
    p: &Provider,
) -> std::result::Result<AsyncSmtpTransport<Tokio1Executor>, Failure> {
    let host = p.s("host");
    let port: u16 = p.s("port").parse().unwrap_or(587);
    if !s.allow_private {
        let addrs = tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| Failure::Transient(format!("couldn't look up {host}: {e}")))?;
        if addrs
            .into_iter()
            .any(|a| !floor_core::net::is_public(a.ip()))
        {
            return Err(Failure::Permanent(format!(
                "{host} is a private address; Floor sends only to servers on the internet"
            )));
        }
    }
    let builder = match p.s("security").as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&host),
        "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host),
        _ => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(
            &host,
        )),
    }
    .map_err(|e| Failure::Permanent(format!("SMTP server {host}: {}", chain(&e))))?;
    let mut builder = builder.port(port).timeout(Some(Duration::from_secs(20)));
    let user = p.s("username");
    if !user.is_empty() {
        builder = builder.credentials(Credentials::new(user, p.secret("password")));
    }
    Ok(builder.build())
}

async fn smtp_send(s: &NotifyState, p: &Provider, m: &Email<'_>) -> Sent {
    let transport = smtp_transport(s, p).await?;
    let bad = |e: lettre::address::AddressError| Failure::Permanent(format!("address: {e}"));
    let from = Mailbox::new(
        (!m.from_name.is_empty()).then(|| m.from_name.to_owned()),
        m.from.parse().map_err(bad)?,
    );
    let domain = m.from.rsplit('@').next().unwrap_or("floor");
    let mut builder = lettre::Message::builder()
        .from(from)
        .to(Mailbox::new(None, m.to.parse().map_err(bad)?))
        .subject(m.subject)
        .message_id(Some(format!("<{}@{domain}>", m.id)))
        .user_agent("Floor".to_owned());
    let reply_to = p.s("reply_to");
    if !reply_to.is_empty() {
        builder = builder.reply_to(Mailbox::new(None, reply_to.parse().map_err(bad)?));
    }
    let message = match m.html {
        Some(html) => builder.multipart(MultiPart::alternative_plain_html(
            m.text.to_owned(),
            html.to_owned(),
        )),
        None => builder
            .header(header::ContentType::TEXT_PLAIN)
            .body(m.text.to_owned()),
    }
    .map_err(|e| Failure::Permanent(format!("building the email: {e}")))?;
    match transport.send(message).await {
        Ok(r) => {
            let said = format!("{} {}", r.code(), r.message().collect::<Vec<_>>().join(" "));
            Ok(Accepted {
                note: format!("{} took it: {said}", p.s("host")),
                reference: Some(said),
            })
        }
        Err(e) if e.is_permanent() => {
            let code = e.status().map(|c| c.to_string()).unwrap_or_default();
            let why = chain(&e);
            if ["550", "551", "553"].contains(&code.as_str()) {
                Err(Failure::Bounce(why))
            } else {
                Err(Failure::Permanent(why))
            }
        }
        Err(e) => Err(Failure::Transient(chain(&e))),
    }
}

// --- SMS -------------------------------------------------------------------------------------

pub(crate) struct Sms<'a> {
    pub id: Uuid,
    pub project: &'a str,
    pub to: &'a str,
    pub text: &'a str,
}

pub(crate) async fn send_sms(s: &NotifyState, p: &Provider, m: &Sms<'_>) -> Sent {
    match p.kind {
        ProviderKind::Twilio => {
            let sid = p.s("account_sid");
            let mut form = vec![("To", m.to.to_owned()), ("Body", m.text.to_owned())];
            let service = p.s("messaging_service_sid");
            if service.is_empty() {
                form.push(("From", p.s("from")));
            } else {
                form.push(("MessagingServiceSid", service));
            }
            let res = s
                .http
                .post(format!(
                    "https://api.twilio.com/2010-04-01/Accounts/{sid}/Messages.json"
                ))
                .basic_auth(&sid, Some(p.secret("auth_token")))
                .form(&form)
                .send()
                .await;
            let v = answer("Twilio", res, |v| {
                v["message"]
                    .as_str()
                    .map(|m| format!("{m} (code {})", v["code"]))
            })
            .await?;
            let id = v["sid"].as_str().map(str::to_owned);
            Ok(Accepted {
                note: format!(
                    "Twilio took it ({}, {})",
                    id.as_deref().unwrap_or("no id"),
                    v["status"].as_str().unwrap_or("queued")
                ),
                reference: id,
            })
        }
        ProviderKind::Vonage => {
            let unicode = !m.text.is_ascii();
            let mut form = vec![
                ("api_key", p.s("api_key")),
                ("api_secret", p.secret("api_secret")),
                ("from", p.s("from").trim_start_matches('+').to_owned()),
                ("to", m.to.trim_start_matches('+').to_owned()),
                ("text", m.text.to_owned()),
                ("client-ref", m.id.to_string()),
            ];
            if unicode {
                form.push(("type", "unicode".into()));
            }
            let res = s
                .http
                .post("https://rest.nexmo.com/sms/json")
                .form(&form)
                .send()
                .await;
            let v = answer("Vonage", res, |v| {
                v["error-text"].as_str().map(str::to_owned)
            })
            .await?;
            let first = &v["messages"][0];
            match first["status"].as_str().unwrap_or("") {
                "0" => {
                    let id = first["message-id"].as_str().map(str::to_owned);
                    Ok(Accepted {
                        note: format!("Vonage took it ({})", id.as_deref().unwrap_or("no id")),
                        reference: id,
                    })
                }
                // Throttled, Vonage's own trouble, or credentials that may be fixed.
                code @ ("1" | "4" | "5" | "8" | "9") => Err(Failure::Transient(format!(
                    "Vonage refused it ({code}): {}",
                    first["error-text"].as_str().unwrap_or("")
                ))),
                code => Err(Failure::Permanent(format!(
                    "Vonage refused it ({code}): {}",
                    first["error-text"].as_str().unwrap_or("")
                ))),
            }
        }
        ProviderKind::Webhook => {
            let body = json!({
                "id": m.id, "project": m.project, "channel": "sms", "to": m.to, "text": m.text,
            })
            .to_string();
            let t = now_unix();
            let sig = hex::encode(hmac_sha256(
                p.secret("signing_secret").as_bytes(),
                format!("{t}.{body}").as_bytes(),
            ));
            let res = s
                .hook_http
                .post(p.s("url"))
                .header("content-type", "application/json")
                .header("floor-signature", format!("t={t},v1={sig}"))
                .body(body)
                .send()
                .await;
            let v = answer("Your endpoint", res, |v| {
                v["error"].as_str().map(str::to_owned)
            })
            .await?;
            let id = v["id"]
                .as_str()
                .or_else(|| v["reference"].as_str())
                .map(str::to_owned);
            Ok(Accepted {
                note: "your endpoint took it".into(),
                reference: id,
            })
        }
        other => Err(Failure::Permanent(format!(
            "{} doesn't send SMS",
            crate::providers::display(other)
        ))),
    }
}

// --- push: Firebase and Apple ----------------------------------------------------------------

pub(crate) struct Push<'a> {
    pub token: &'a str,
    pub title: Option<&'a str>,
    pub body: &'a str,
    pub data: Option<&'a Value>,
}

fn sign_rs256(pem: &str, input: &str) -> std::result::Result<String, String> {
    use rsa::pkcs1v15::SigningKey;
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::signature::{SignatureEncoding, Signer};
    let key = rsa::RsaPrivateKey::from_pkcs8_pem(pem)
        .map_err(|e| format!("the service account's private key: {e}"))?;
    let sig = SigningKey::<rsa::sha2::Sha256>::new(key).sign(input.as_bytes());
    Ok(URL_SAFE_NO_PAD.encode(sig.to_bytes()))
}

/// An OAuth token for Firebase Cloud Messaging, from the service account's key.
async fn fcm_token(s: &NotifyState, p: &Provider) -> std::result::Result<String, Failure> {
    if let Some(t) = s.tokens.get(p.id) {
        return Ok(t);
    }
    let account: Value = serde_json::from_str(&p.secret("service_account"))
        .map_err(|_| Failure::Transient("the service account isn't JSON".into()))?;
    let email = account["client_email"].as_str().unwrap_or_default();
    let pem = account["private_key"].as_str().unwrap_or_default();
    let uri = account["token_uri"]
        .as_str()
        .unwrap_or("https://oauth2.googleapis.com/token");
    let now = now_unix();
    let head = URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "typ": "JWT"}).to_string());
    let claims = URL_SAFE_NO_PAD.encode(
        json!({
            "iss": email, "scope": "https://www.googleapis.com/auth/firebase.messaging",
            "aud": uri, "iat": now, "exp": now + 3600,
        })
        .to_string(),
    );
    let input = format!("{head}.{claims}");
    let sig = sign_rs256(pem, &input).map_err(Failure::Transient)?;
    let res = s
        .http
        .post(uri)
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", &format!("{input}.{sig}")),
        ])
        .send()
        .await;
    let v = answer("Google", res, |v| {
        v["error_description"]
            .as_str()
            .or_else(|| v["error"].as_str())
            .map(str::to_owned)
    })
    .await
    // A refused key won't work on another try either, until someone fixes it.
    .map_err(|f| Failure::Transient(f.why().to_owned()))?;
    let token = v["access_token"]
        .as_str()
        .ok_or_else(|| Failure::Transient("Google gave no access token".into()))?
        .to_owned();
    let valid = v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(300);
    s.tokens
        .put(p.id, token.clone(), Duration::from_secs(valid.max(60)));
    Ok(token)
}

/// FCM wants every data value as a string.
fn string_data(data: Option<&Value>) -> Option<Map<String, Value>> {
    let obj = data?.as_object()?;
    Some(
        obj.iter()
            .map(|(k, v)| {
                let s = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                (k.clone(), Value::String(s))
            })
            .collect(),
    )
}

pub(crate) async fn send_fcm(s: &NotifyState, p: &Provider, m: &Push<'_>) -> Sent {
    let token = fcm_token(s, p).await?;
    let mut notification = json!({ "body": m.body });
    if let Some(t) = m.title {
        notification["title"] = json!(t);
    }
    let mut message = json!({ "token": m.token, "notification": notification });
    if let Some(d) = string_data(m.data) {
        message["data"] = Value::Object(d);
    }
    let res = s
        .http
        .post(format!(
            "https://fcm.googleapis.com/v1/projects/{}/messages:send",
            p.s("project_id")
        ))
        .bearer_auth(token)
        .json(&json!({ "message": message }))
        .send()
        .await;
    let gone = |v: &Value| {
        v["error"]["details"]
            .as_array()
            .is_some_and(|d| d.iter().any(|x| x["errorCode"] == "UNREGISTERED"))
            || v["error"]["status"] == "NOT_FOUND"
    };
    let res =
        res.map_err(|e| Failure::Transient(format!("couldn't reach Firebase: {}", chain(&e))))?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if status.is_success() {
        let id = v["name"].as_str().map(str::to_owned);
        return Ok(Accepted {
            note: "Firebase took it".into(),
            reference: id,
        });
    }
    let why = format!(
        "Firebase answered {}: {}",
        status.as_u16(),
        v["error"]["message"].as_str().unwrap_or("")
    );
    if gone(&v) {
        forget_if_auth(s, p, status);
        return Err(Failure::Gone(why));
    }
    forget_if_auth(s, p, status);
    Err(
        if status.as_u16() == 429
            || status.is_server_error()
            || [401, 403].contains(&status.as_u16())
        {
            Failure::Transient(why)
        } else {
            Failure::Permanent(why)
        },
    )
}

fn forget_if_auth(s: &NotifyState, p: &Provider, status: reqwest::StatusCode) {
    if status.as_u16() == 401 {
        forget(s, p.id);
    }
}

/// Apple's signing key from its `.p8` file.
pub(crate) fn apns_key(pem: &str) -> Result<p256::ecdsa::SigningKey> {
    use p256::pkcs8::DecodePrivateKey;
    p256::ecdsa::SigningKey::from_pkcs8_pem(pem.trim()).map_err(|_| {
        Error::invalid("private_key is the .p8 key file from Apple (-----BEGIN PRIVATE KEY----- …)")
    })
}

/// Apple's provider token: an ES256 JWT, reused for 50 minutes (Apple wants it under an hour old
/// and not new more often than every 20 minutes).
fn apns_token(s: &NotifyState, p: &Provider) -> std::result::Result<String, Failure> {
    use p256::ecdsa::signature::Signer;
    if let Some(t) = s.tokens.get(p.id) {
        return Ok(t);
    }
    let key = apns_key(&p.secret("private_key")).map_err(|e| Failure::Transient(e.to_string()))?;
    let head = URL_SAFE_NO_PAD.encode(json!({"alg": "ES256", "kid": p.s("key_id")}).to_string());
    let claims =
        URL_SAFE_NO_PAD.encode(json!({"iss": p.s("team_id"), "iat": now_unix()}).to_string());
    let input = format!("{head}.{claims}");
    let sig: p256::ecdsa::Signature = key.sign(input.as_bytes());
    let token = format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()));
    s.tokens
        .put(p.id, token.clone(), Duration::from_secs(50 * 60));
    Ok(token)
}

pub(crate) async fn send_apns(s: &NotifyState, p: &Provider, m: &Push<'_>) -> Sent {
    let token = apns_token(s, p)?;
    let host = if p.s("environment") == "sandbox" {
        "api.sandbox.push.apple.com"
    } else {
        "api.push.apple.com"
    };
    let mut alert = json!({ "body": m.body });
    if let Some(t) = m.title {
        alert["title"] = json!(t);
    }
    let mut payload = json!({ "aps": { "alert": alert, "sound": "default" } });
    if let Some(Value::Object(d)) = m.data {
        for (k, v) in d {
            if k != "aps" {
                payload[k] = v.clone();
            }
        }
    }
    let res = s
        .http
        .post(format!("https://{host}/3/device/{}", m.token))
        .bearer_auth(token)
        .header("apns-topic", p.s("bundle_id"))
        .header("apns-push-type", "alert")
        .header("apns-priority", "10")
        .json(&payload)
        .send()
        .await
        .map_err(|e| Failure::Transient(format!("couldn't reach Apple: {}", chain(&e))))?;
    let status = res.status();
    let id = res
        .headers()
        .get("apns-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if status.is_success() {
        return Ok(Accepted {
            note: "Apple took it".into(),
            reference: id,
        });
    }
    let v: Value = res.json().await.unwrap_or(Value::Null);
    let reason = v["reason"].as_str().unwrap_or("").to_owned();
    let why = format!("Apple answered {}: {reason}", status.as_u16());
    if status.as_u16() == 403 && reason.contains("Token") {
        // Our provider token: make a new one next time.
        forget(s, p.id);
    }
    Err(match (status.as_u16(), reason.as_str()) {
        (410, _) | (400, "BadDeviceToken" | "DeviceTokenNotForTopic") => Failure::Gone(why),
        (429 | 403, _) | (500..=599, _) => Failure::Transient(why),
        _ => Failure::Permanent(why),
    })
}

/// A push token for Firebase or Apple, as far as Floor can tell.
pub(crate) fn valid_device_token(kind: floor::api::PushKind, token: &str) -> bool {
    match kind {
        floor::api::PushKind::Apns => {
            (64..=200).contains(&token.len()) && token.chars().all(|c| c.is_ascii_hexdigit())
        }
        floor::api::PushKind::Fcm => {
            (20..=4096).contains(&token.len())
                && token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ":_-.".contains(c))
        }
        floor::api::PushKind::Expo => crate::push::valid_token(token),
    }
}

// --- checking --------------------------------------------------------------------------------

/// Whether Floor can use the provider: its server answers and takes the credentials, where
/// that can be asked without sending anything.
pub(crate) async fn check(s: &NotifyState, p: &Provider) -> std::result::Result<(), String> {
    let why = |f: Failure| f.why().to_owned();
    match p.kind {
        ProviderKind::Smtp => {
            let t = smtp_transport(s, p).await.map_err(why)?;
            match t.test_connection().await {
                Ok(true) => Ok(()),
                Ok(false) => Err(format!("{} didn't answer", p.s("host"))),
                Err(e) => Err(chain(&e)),
            }
        }
        ProviderKind::Resend => {
            let res = s
                .http
                .get("https://api.resend.com/domains")
                .bearer_auth(p.secret("api_key"))
                .send()
                .await;
            match answer("Resend", res, |v| v["message"].as_str().map(str::to_owned)).await {
                Ok(_) => Ok(()),
                // A sending-only key can't list domains, and that's all it needs.
                Err(f) if f.why().contains("restricted") => Ok(()),
                Err(f) => Err(why(f)),
            }
        }
        ProviderKind::Postmark => {
            let res = s
                .http
                .get("https://api.postmarkapp.com/server")
                .header("accept", "application/json")
                .header("x-postmark-server-token", p.secret("server_token"))
                .send()
                .await;
            answer("Postmark", res, |v| {
                v["Message"].as_str().map(str::to_owned)
            })
            .await
            .map(|_| ())
            .map_err(why)
        }
        ProviderKind::Ses => ses(s, p, "GET", "/v2/email/account", "")
            .await
            .map(|_| ())
            .map_err(why),
        ProviderKind::Twilio => {
            let sid = p.s("account_sid");
            let res = s
                .http
                .get(format!(
                    "https://api.twilio.com/2010-04-01/Accounts/{sid}.json"
                ))
                .basic_auth(&sid, Some(p.secret("auth_token")))
                .send()
                .await;
            answer("Twilio", res, |v| v["message"].as_str().map(str::to_owned))
                .await
                .map(|_| ())
                .map_err(why)
        }
        ProviderKind::Vonage => {
            let res = s
                .http
                .get("https://rest.nexmo.com/account/get-balance")
                .query(&[
                    ("api_key", p.s("api_key")),
                    ("api_secret", p.secret("api_secret")),
                ])
                .send()
                .await;
            answer("Vonage", res, |v| {
                v["error-code-label"].as_str().map(str::to_owned)
            })
            .await
            .map(|_| ())
            .map_err(why)
        }
        ProviderKind::Fcm => {
            forget(s, p.id);
            fcm_token(s, p).await.map(|_| ()).map_err(why)
        }
        ProviderKind::Apns => {
            forget(s, p.id);
            apns_token(s, p).map(|_| ()).map_err(why)
        }
        // What Meta says about the number, with the token.
        ProviderKind::WhatsappCloud => crate::whatsapp::refresh(s, p).await,
        ProviderKind::Webhook | ProviderKind::Expo => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones() {
        assert_eq!(phone("+92 345 555-0977").unwrap(), "+923455550977");
        assert_eq!(phone("0044 7700 900123").unwrap(), "+447700900123");
        assert!(phone("0345 5550977").is_err());
        assert!(phone("+12").is_err());
        assert!(phone("+44 7700 abc").is_err());
    }

    #[test]
    fn sigv4_matches_aws_example() {
        // The shape AWS documents: date-scoped key, hex signature, the three signed headers.
        let now = time::macros::datetime!(2015-08-30 12:36:00 UTC);
        let h = sigv4(&SigV4 {
            method: "POST",
            host: "email.us-east-1.amazonaws.com",
            path: "/v2/email/outbound-emails",
            region: "us-east-1",
            service: "ses",
            access_key: "AKIDEXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
            body: "{}",
            now,
        });
        assert_eq!(h[0], ("x-amz-date", "20150830T123600Z".to_owned()));
        assert!(h[1].1.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/ses/aws4_request, SignedHeaders=content-type;host;x-amz-date, Signature="
        ));
        assert_eq!(h[1].1.rsplit('=').next().unwrap().len(), 64);
    }

    #[test]
    fn device_tokens() {
        use floor::api::PushKind;
        assert!(valid_device_token(PushKind::Apns, &"ab".repeat(32)));
        assert!(!valid_device_token(PushKind::Apns, "xyz"));
        assert!(valid_device_token(
            PushKind::Fcm,
            "dGVzdA:APA91bH-abc_DEF.123456789"
        ));
        assert!(!valid_device_token(
            PushKind::Fcm,
            "has space in it, which isn't a token"
        ));
    }

    #[test]
    fn mailboxes() {
        assert_eq!(mailbox("", "a@b.co"), "a@b.co");
        assert_eq!(
            mailbox("Acme \"Ops\"", "a@b.co"),
            "\"Acme \\\"Ops\\\"\" <a@b.co>"
        );
    }
}
