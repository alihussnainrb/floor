//! `Cx`'s calls over the bindings socket (docs/functions.md, "The bindings"). Which socket it is
//! says whose calls they are. They're the link's own ([`Call`], [`Reply`]), one per request to
//! `/v1/call`, so everything `Cx` does on a linked backend it does here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use bytes::Bytes;
use http::{Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::{SendRequest, handshake};
use hyper_util::rt::TokioIo;
use serde_json::Value;

use super::tokens::{Token, Tokens};
use super::{Config, UNREAD};
use crate::cx::FloorApi;
use crate::handler::BoxFuture;
use crate::link::{CALL_TIMEOUT, Call, Reply, User};
use crate::ws::Io;

/// Connections kept for the next call.
const MAX_IDLE: usize = 32;
/// How long a device's organization is believed: devices move between them.
const ORG_FOR: Duration = Duration::from_secs(60);
const MAX_ORGS: usize = 10_000;

enum Target {
    #[cfg(unix)]
    Unix(std::path::PathBuf),
    /// `floor dev`: an address, and what comes before each call's path.
    Tcp(String, String),
}

type Conn = SendRequest<Full<Bytes>>;

/// A device's organization: its id and slug.
type Org = (Option<String>, Option<String>);

pub(crate) struct Bindings(Arc<Inner>);

struct Inner {
    /// `None` when the instance wasn't told where: every call says so.
    to: Option<Target>,
    idle: Mutex<Vec<Conn>>,
    tokens: Tokens,
    /// One read of the keys at a time; the rest wait for it.
    reading: tokio::sync::Mutex<()>,
    orgs: Mutex<HashMap<String, (Org, Instant)>>,
}

impl Bindings {
    pub fn new(c: &Config) -> anyhow::Result<Self> {
        let to = match c.bindings.as_str() {
            "" => None,
            #[cfg(unix)]
            b if b.starts_with("unix:") => Some(Target::Unix(b["unix:".len()..].into())),
            b => match b.strip_prefix("http://") {
                Some(url) => {
                    let url = url.trim_end_matches('/');
                    let (at, base) = url.split_at(url.find('/').unwrap_or(url.len()));
                    Some(Target::Tcp(at.to_owned(), base.to_owned()))
                }
                None => bail!("FLOOR_BINDINGS = {b:?}: unix:<path> or http://<host>:<port>"),
            },
        };
        Ok(Self(Arc::new(Inner {
            to,
            idle: Mutex::default(),
            tokens: Tokens::new(&c.project, &c.issuer, &c.jwks),
            reading: tokio::sync::Mutex::default(),
            orgs: Mutex::default(),
        })))
    }
}

impl FloorApi for Bindings {
    fn call(&self, call: Call) -> BoxFuture<Result<Reply, String>> {
        let floor = self.0.clone();
        Box::pin(async move {
            match call {
                Call::VerifyUser { token } => {
                    floor.user(&token).await.map(|u| Reply::User(Box::new(u)))
                }
                call => floor.call(&call).await,
            }
        })
    }
}

impl Inner {
    async fn connect(&self) -> anyhow::Result<Conn> {
        let to = self
            .to
            .as_ref()
            .context("this function isn't connected to Floor (FLOOR_BINDINGS isn't set)")?;
        let io: Box<dyn Io> = match to {
            #[cfg(unix)]
            Target::Unix(path) => Box::new(tokio::net::UnixStream::connect(path).await?),
            Target::Tcp(at, _) => {
                let s = tokio::net::TcpStream::connect(at).await?;
                let _ = s.set_nodelay(true);
                Box::new(s)
            }
        };
        let (conn, driver) = handshake(TokioIo::new(io)).await?;
        tokio::spawn(async move {
            let _ = driver.await;
        });
        Ok(conn)
    }

    /// A connection that's free: one kept from before, or a new one.
    async fn connection(&self) -> anyhow::Result<Conn> {
        loop {
            let kept = self.idle.lock().expect("idle").pop();
            let Some(mut c) = kept else {
                return self.connect().await;
            };
            if c.ready().await.is_ok() {
                return Ok(c);
            }
        }
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Bytes,
    ) -> anyhow::Result<(StatusCode, Bytes)> {
        let path = match &self.to {
            Some(Target::Tcp(_, base)) => format!("{base}{path}"),
            _ => path.to_owned(),
        };
        let request = || {
            Request::builder()
                .method(method.clone())
                .uri(&path)
                .header(header::HOST, "floor")
                .header(header::CONTENT_TYPE, "application/x-postcard")
                .body(Full::new(body.clone()))
        };
        let exchange = async {
            let mut conn = self.connection().await?;
            let answer = match conn.send_request(request()?).await {
                Ok(r) => r,
                // It closed before the call went out on it, so Floor hasn't seen it.
                Err(e) if e.is_canceled() => {
                    conn = self.connect().await?;
                    conn.send_request(request()?).await?
                }
                Err(e) => return Err(e.into()),
            };
            let status = answer.status();
            let body = answer.into_body().collect().await?.to_bytes();
            let mut idle = self.idle.lock().expect("idle");
            if idle.len() < MAX_IDLE {
                idle.push(conn);
            }
            anyhow::Ok((status, body))
        };
        // Floor gives up on a call sooner; this is for a Floor that's gone.
        tokio::time::timeout(CALL_TIMEOUT + Duration::from_secs(5), exchange)
            .await
            .context("Floor didn't answer in time")?
    }

    async fn call(&self, call: &Call) -> Result<Reply, String> {
        let body = crate::link::to_bytes(call).map_err(|e| e.to_string())?;
        let (status, answer) = self
            .send(Method::POST, "/v1/call", body.into())
            .await
            .map_err(|e| format!("calling Floor failed: {e:#}"))?;
        if status.is_success() {
            return crate::link::decode(&answer).map_err(|e| e.to_string());
        }
        Err(refusal(status, &answer))
    }

    /// Who a token belongs to, checked here.
    async fn user(self: &Arc<Self>, token: &str) -> Result<User, String> {
        let t = Token::parse(token)?;
        let mut key = self.tokens.key(&t.kid);
        if key.is_none() {
            self.read_keys(true, &t.kid).await;
            key = self.tokens.key(&t.kid);
        } else if self.tokens.should_read(false) {
            let floor = self.clone();
            tokio::spawn(async move { floor.fetch_keys().await });
        }
        let key = key.ok_or("signed with a key this project doesn't use")?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut user = self.tokens.check(&t, &key, now)?;
        if let Some(device) = &user.device {
            (user.org_id, user.org) = self.org_of(device).await?;
        }
        Ok(user)
    }

    /// Reads the keys for a token that names one it doesn't know, unless another request just did.
    async fn read_keys(&self, unknown: bool, kid: &str) {
        let _one = self.reading.lock().await;
        if self.tokens.key(kid).is_none() && self.tokens.should_read(unknown) {
            self.fetch_keys().await;
        }
    }

    async fn fetch_keys(&self) {
        let read = async {
            let (status, body) = self.send(Method::GET, "/v1/jwks", Bytes::new()).await?;
            if !status.is_success() {
                bail!(refusal(status, &body));
            }
            anyhow::Ok(serde_json::from_slice::<Value>(&body)?)
        };
        match read.await {
            Ok(jwks) => self.tokens.replace(&jwks),
            Err(e) => tracing::warn!("reading Floor's token keys failed: {e:#}"),
        }
    }

    /// A device's organization: its registry entry's, not the token's, because devices move.
    async fn org_of(&self, device: &str) -> Result<Org, String> {
        if let Some((org, at)) = self.orgs.lock().expect("orgs").get(device)
            && at.elapsed() < ORG_FOR
        {
            return Ok(org.clone());
        }
        let ask = Call::DeviceGet {
            device: device.to_owned(),
        };
        let org = match self.call(&ask).await {
            Ok(Reply::Json(j)) => {
                let d: Value = serde_json::from_str(&j).map_err(|e| format!("{UNREAD}{e}"))?;
                let text = |k: &str| d[k].as_str().map(str::to_owned);
                (text("org_id"), text("org"))
            }
            // Deleted since its token was made: in no organization.
            Err(e) if e.starts_with("not_found: ") => (None, None),
            Ok(_) => return Err(format!("{UNREAD}Floor's answer isn't a device")),
            Err(e) => return Err(format!("{UNREAD}{e}")),
        };
        let mut orgs = self.orgs.lock().expect("orgs");
        if orgs.len() >= MAX_ORGS {
            orgs.clear();
        }
        orgs.insert(device.to_owned(), (org.clone(), Instant::now()));
        Ok(org)
    }
}

/// A refusal as the link says it: `not_found: …`, or only why when there's no such kind.
fn refusal(status: StatusCode, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let e = &v["error"];
    let message = e["message"].as_str().unwrap_or("no reason given");
    match e["code"].as_str() {
        Some(
            code @ ("invalid" | "not_found" | "conflict" | "forbidden" | "unauthorized"
            | "too_many"),
        ) => format!("{code}: {message}"),
        Some(_) => message.to_owned(),
        None => format!("Floor answered {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_may_have_a_path() {
        let to = |b: &str| {
            let c = Config {
                bindings: b.into(),
                ..Config::default()
            };
            match Bindings::new(&c).unwrap().0.to.as_ref() {
                Some(Target::Tcp(at, base)) => (at.clone(), base.clone()),
                _ => panic!("{b} isn't a URL"),
            }
        };
        let at = "127.0.0.1:7801".to_owned();
        assert_eq!(to("http://127.0.0.1:7801/"), (at.clone(), String::new()));
        assert_eq!(to("http://127.0.0.1:7801/a1"), (at, "/a1".into()));
    }
}
