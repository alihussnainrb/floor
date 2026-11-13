//! DNS-01: the certificate authority looks for a TXT record at `_acme-challenge.<domain>`. It's
//! the only way to get a wildcard certificate (`*.preview.inlights.ai`), which covers every
//! preview hostname with one certificate and one DNS record. Floor writes the record through
//! the DNS provider's API, then removes it.

use std::time::Duration;

use anyhow::{Context, bail};
use serde_json::{Value, json};

/// Where challenge records are written.
#[derive(Debug, Clone)]
pub enum DnsProvider {
    /// Cloudflare's API, with a token allowed `Zone:DNS:Edit` on the zone.
    Cloudflare { api_token: String, api_url: String },
    /// Pebble's challenge test server (`/set-txt`, `/clear-txt`), for tests.
    Challtestsrv { url: String },
}

pub const CLOUDFLARE_API: &str = "https://api.cloudflare.com/client/v4";

/// A record to remove once the order is done.
pub struct Placed {
    zone: Option<String>,
    id: Option<String>,
    name: String,
}

/// `*.preview.inlights.ai` → `_acme-challenge.preview.inlights.ai`.
pub fn challenge_name(identifier: &str) -> String {
    format!("_acme-challenge.{}", identifier.trim_start_matches("*."))
}

async fn cloudflare(
    http: &reqwest::Client,
    token: &str,
    method: reqwest::Method,
    url: &str,
    body: Option<Value>,
) -> anyhow::Result<Value> {
    let mut req = http.request(method, url).bearer_auth(token);
    if let Some(b) = body {
        req = req.json(&b);
    }
    let v: Value = req
        .send()
        .await
        .context("calling Cloudflare")?
        .json()
        .await
        .context("reading Cloudflare's answer")?;
    if v["success"] != true {
        bail!("Cloudflare refused: {}", v["errors"]);
    }
    Ok(v)
}

impl DnsProvider {
    /// Write the TXT record. Returns what to pass to [`DnsProvider::remove`].
    pub async fn place(
        &self,
        http: &reqwest::Client,
        name: &str,
        value: &str,
    ) -> anyhow::Result<Placed> {
        match self {
            Self::Cloudflare { api_token, api_url } => {
                // The zone is the longest suffix of the name Cloudflare knows.
                let labels: Vec<&str> = name.split('.').collect();
                let mut zone = None;
                for i in 1..labels.len().saturating_sub(1) {
                    let candidate = labels[i..].join(".");
                    let v = cloudflare(
                        http,
                        api_token,
                        reqwest::Method::GET,
                        &format!("{api_url}/zones?name={candidate}"),
                        None,
                    )
                    .await?;
                    if let Some(id) = v["result"][0]["id"].as_str() {
                        zone = Some(id.to_owned());
                        break;
                    }
                }
                let zone = zone.with_context(|| {
                    format!("no Cloudflare zone for {name}; does the token reach it?")
                })?;
                let v = cloudflare(
                    http,
                    api_token,
                    reqwest::Method::POST,
                    &format!("{api_url}/zones/{zone}/dns_records"),
                    Some(json!({ "type": "TXT", "name": name, "content": value, "ttl": 60 })),
                )
                .await?;
                Ok(Placed {
                    id: v["result"]["id"].as_str().map(str::to_owned),
                    zone: Some(zone),
                    name: name.to_owned(),
                })
            }
            Self::Challtestsrv { url } => {
                http.post(format!("{url}/set-txt"))
                    .json(&json!({ "host": format!("{name}."), "value": value }))
                    .send()
                    .await?
                    .error_for_status()?;
                Ok(Placed {
                    zone: None,
                    id: None,
                    name: name.to_owned(),
                })
            }
        }
    }

    pub async fn remove(&self, http: &reqwest::Client, placed: Placed) {
        let r = match self {
            Self::Cloudflare { api_token, api_url } => match (&placed.zone, &placed.id) {
                (Some(z), Some(id)) => cloudflare(
                    http,
                    api_token,
                    reqwest::Method::DELETE,
                    &format!("{api_url}/zones/{z}/dns_records/{id}"),
                    None,
                )
                .await
                .map(|_| ()),
                _ => Ok(()),
            },
            Self::Challtestsrv { url } => http
                .post(format!("{url}/clear-txt"))
                .json(&json!({ "host": format!("{}.", placed.name) }))
                .send()
                .await
                .map(|_| ())
                .map_err(Into::into),
        };
        if let Err(e) = r {
            tracing::warn!(record = %placed.name, error = %e, "removing the challenge record failed");
        }
    }

    /// How long to give the record to reach the CA's resolvers.
    pub fn settle(&self) -> Duration {
        match self {
            Self::Cloudflare { .. } => Duration::from_secs(15),
            Self::Challtestsrv { .. } => Duration::from_millis(200),
        }
    }
}

/// Does `wildcard` (`*.a.b`) cover `host` (`x.a.b`, one label deeper)?
pub fn covers(wildcard: &str, host: &str) -> bool {
    match (wildcard.strip_prefix("*."), host.split_once('.')) {
        (Some(base), Some((label, rest))) => !label.is_empty() && rest == base,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_cover_one_label() {
        assert!(covers(
            "*.preview.inlights.ai",
            "dash-sl-pr-4.preview.inlights.ai"
        ));
        assert!(!covers("*.preview.inlights.ai", "a.b.preview.inlights.ai"));
        assert!(!covers("*.preview.inlights.ai", "preview.inlights.ai"));
        assert!(!covers("preview.inlights.ai", "x.preview.inlights.ai"));
        assert_eq!(
            challenge_name("*.preview.inlights.ai"),
            "_acme-challenge.preview.inlights.ai"
        );
    }

    #[tokio::test]
    async fn cloudflare_records_go_in_and_out() {
        use std::sync::{Arc, Mutex};

        use axum::extract::{Query, State};
        use axum::routing::{delete, get};

        type Log = Arc<Mutex<Vec<String>>>;
        let log: Log = Arc::default();
        let zones =
            |State(log): State<Log>, Query(q): Query<std::collections::HashMap<String, String>>| async move {
                let name = q.get("name").cloned().unwrap_or_default();
                log.lock().unwrap().push(format!("zones?name={name}"));
                let result = if name == "inlights.ai" {
                    json!([{"id": "z1"}])
                } else {
                    json!([])
                };
                axum::Json(json!({"success": true, "result": result}))
            };
        let create = |State(log): State<Log>, axum::Json(b): axum::Json<Value>| async move {
            log.lock().unwrap().push(format!(
                "create {} {} {}",
                b["type"], b["name"], b["content"]
            ));
            axum::Json(json!({"success": true, "result": {"id": "r1"}}))
        };
        let remove = |State(log): State<Log>| async move {
            log.lock().unwrap().push("delete z1/r1".into());
            axum::Json(json!({"success": true, "result": {}}))
        };
        let app = axum::Router::new()
            .route("/zones", get(zones))
            .route("/zones/z1/dns_records", axum::routing::post(create))
            .route("/zones/z1/dns_records/r1", delete(remove))
            .with_state(log.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

        let p = DnsProvider::Cloudflare {
            api_token: "t".into(),
            api_url: url,
        };
        let http = reqwest::Client::new();
        let placed = p
            .place(&http, "_acme-challenge.preview.inlights.ai", "abc")
            .await
            .unwrap();
        p.remove(&http, placed).await;
        assert_eq!(
            *log.lock().unwrap(),
            vec![
                "zones?name=preview.inlights.ai".to_owned(),
                "zones?name=inlights.ai".to_owned(),
                r#"create "TXT" "_acme-challenge.preview.inlights.ai" "abc""#.to_owned(),
                "delete z1/r1".to_owned(),
            ]
        );
    }
}
