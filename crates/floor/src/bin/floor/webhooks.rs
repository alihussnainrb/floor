//! `floor webhooks`: each project's webhook endpoints and delivery log, plus `floor webhooks
//! receive`, a local endpoint that checks signatures and prints what arrives (a reference for
//! product receivers).

use std::net::SocketAddr;

use anyhow::{Context, bail};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use clap::Subcommand;
use floor::api::{
    CreateWebhook, UpdateWebhook, WebhookDelivery, WebhookDeliveryDetail, WebhookEndpoint,
    WebhookSecret,
};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Method;
use serde_json::Value;
use sha2::Sha256;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum WebhooksCmd {
    /// Endpoints of one project (or every project).
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// Add an endpoint; prints its signing secret once.
    Add {
        project: String,
        url: String,
        /// Event type or pattern (device.offline, device.*); repeat for several. None = all.
        #[arg(long = "event")]
        events: Vec<String>,
        #[arg(long, default_value = "")]
        description: String,
    },
    /// Change an endpoint.
    Update {
        project: String,
        id: String,
        #[arg(long)]
        url: Option<String>,
        /// Replaces the filter; repeat for several.
        #[arg(long = "event")]
        events: Option<Vec<String>>,
        #[arg(long)]
        description: Option<String>,
        /// `true` or `false`.
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: Option<bool>,
    },
    Remove {
        project: String,
        id: String,
    },
    /// A new signing secret; the old one stops working at once.
    RotateSecret {
        project: String,
        id: String,
    },
    /// Send a webhook.test event to one endpoint.
    Test {
        project: String,
        id: String,
    },
    /// The delivery log, newest first.
    Deliveries {
        #[arg(long)]
        project: Option<String>,
        /// pending, delivered, retrying or failed.
        #[arg(long)]
        status: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: i64,
    },
    /// One delivery: what was sent and what came back.
    Delivery {
        project: String,
        id: String,
    },
    /// Queue a delivery again with fresh attempts.
    Redeliver {
        project: String,
        id: String,
    },
    /// Queue every failed delivery again (of one project, or all).
    RedeliverFailed {
        #[arg(long)]
        project: Option<String>,
    },
    /// Run a local endpoint that checks signatures and prints each event.
    Receive {
        /// The endpoint's signing secret (whsec_…); without it signatures aren't checked.
        #[arg(long, env = "FLOOR_WEBHOOK_SECRET")]
        secret: Option<String>,
        #[arg(long, default_value = "127.0.0.1:4000")]
        listen: SocketAddr,
        /// Answer every request with this status (to try retries).
        #[arg(long, default_value_t = 200)]
        status: u16,
    },
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

fn filter(events: &[String]) -> String {
    if events.is_empty() {
        "every event".into()
    } else {
        events.join(", ")
    }
}

fn print_secret(s: &WebhookSecret) {
    println!("Endpoint {} → {}", s.endpoint.id, s.endpoint.url);
    println!("Signing secret (shown once): {}", s.secret);
}

pub async fn webhooks(client: &Client, cmd: WebhooksCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        WebhooksCmd::List { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/webhooks"),
                None => "/v1/admin/webhooks".into(),
            };
            let list: Vec<WebhookEndpoint> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|e| {
                    [
                        e.id.to_string(),
                        e.project.clone(),
                        e.url.clone(),
                        filter(&e.events),
                        if e.enabled { "on".into() } else { "off".into() },
                        format!(
                            "{}/{} ok · {} failed · {} retrying",
                            e.delivered_24h, e.deliveries_24h, e.failed, e.retrying
                        ),
                    ]
                })
                .collect();
            print_table(
                ["ID", "PROJECT", "URL", "EVENTS", "ENABLED", "LAST 24 H"],
                &rows,
            );
        }
        WebhooksCmd::Add {
            project,
            url,
            events,
            description,
        } => {
            let s: WebhookSecret = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/webhooks"),
                    &CreateWebhook {
                        url,
                        description,
                        events,
                    },
                )
                .await?;
            if json {
                return print_json(&s);
            }
            print_secret(&s);
        }
        WebhooksCmd::Update {
            project,
            id,
            url,
            events,
            description,
            enabled,
        } => {
            let e: WebhookEndpoint = client
                .call(
                    Method::PATCH,
                    &format!("/v1/projects/{project}/webhooks/{id}"),
                    &UpdateWebhook {
                        url,
                        description,
                        events,
                        enabled,
                    },
                )
                .await?;
            if json {
                return print_json(&e);
            }
            println!(
                "{} → {} ({}, {})",
                e.id,
                e.url,
                filter(&e.events),
                if e.enabled { "enabled" } else { "disabled" }
            );
        }
        WebhooksCmd::Remove { project, id } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/webhooks/{id}"),
                    None,
                )
                .await?;
            println!("Removed {id}");
        }
        WebhooksCmd::RotateSecret { project, id } => {
            let s: WebhookSecret = client
                .post_empty(&format!("/v1/projects/{project}/webhooks/{id}/secret"))
                .await?;
            if json {
                return print_json(&s);
            }
            print_secret(&s);
        }
        WebhooksCmd::Test { project, id } => {
            let v: Value = client
                .post_empty(&format!("/v1/projects/{project}/webhooks/{id}/test"))
                .await?;
            if json {
                return print_json(&v);
            }
            println!(
                "Queued test delivery {}",
                v["delivery"].as_str().unwrap_or("?")
            );
        }
        WebhooksCmd::Deliveries {
            project,
            status,
            limit,
        } => {
            let mut path = match &project {
                Some(p) => format!("/v1/projects/{p}/webhook-deliveries?limit={limit}"),
                None => format!("/v1/admin/webhooks/deliveries?limit={limit}"),
            };
            if let Some(s) = &status {
                path.push_str(&format!("&status={s}"));
            }
            let list: Vec<WebhookDelivery> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|d| {
                    [
                        d.id.to_string(),
                        when(d.created_at),
                        d.event.clone(),
                        d.url.clone(),
                        format!("{:?}", d.status).to_lowercase(),
                        match (d.last_status_code, &d.last_error) {
                            (Some(c), _) => format!("{c} · attempt {}", d.attempts),
                            (None, Some(e)) => format!("{e} · attempt {}", d.attempts),
                            (None, None) => "not tried yet".into(),
                        },
                    ]
                })
                .collect();
            print_table(["ID", "CREATED", "EVENT", "URL", "STATUS", "LAST"], &rows);
        }
        WebhooksCmd::Delivery { project, id } => {
            let d: WebhookDeliveryDetail = client
                .get(&format!("/v1/projects/{project}/webhook-deliveries/{id}"))
                .await?;
            if json {
                return print_json(&d);
            }
            let x = &d.delivery;
            println!("Delivery  {}", x.id);
            println!("Event     {} ({})", x.event, x.event_id);
            println!("To        {}", x.url);
            println!("Status    {:?} after {} attempts", x.status, x.attempts);
            if let Some(next) = x.next_attempt_at {
                println!("Next try  {}", when(next));
            }
            if let Some(c) = x.last_status_code {
                println!(
                    "Answer    HTTP {c} in {} ms",
                    x.last_latency_ms.unwrap_or_default()
                );
            }
            if let Some(e) = &x.last_error {
                println!("Error     {e}");
            }
            println!("\nBody\n{}", serde_json::to_string_pretty(&d.body)?);
            if let Some(r) = &d.last_response {
                println!("\nResponse\n{r}");
            }
        }
        WebhooksCmd::Redeliver { project, id } => {
            let _: Value = client
                .post_empty(&format!(
                    "/v1/projects/{project}/webhook-deliveries/{id}/redeliver"
                ))
                .await?;
            println!("Queued {id} again");
        }
        WebhooksCmd::RedeliverFailed { project } => {
            let path = match &project {
                Some(p) => format!("/v1/projects/{p}/webhook-deliveries/redeliver-failed"),
                None => "/v1/admin/webhooks/deliveries/redeliver-failed".into(),
            };
            let v: Value = client.post_empty(&path).await?;
            println!("Queued {} failed deliveries again", v["requeued"]);
        }
        WebhooksCmd::Receive {
            secret,
            listen,
            status,
        } => receive(secret, listen, status).await?,
    }
    Ok(())
}

/// Check `Floor-Signature: t=<unix>,v1=<hex>` against the body; reject stale timestamps.
pub fn verify(secret: &str, header: &str, body: &[u8], now: i64) -> anyhow::Result<()> {
    let mut t = None;
    let mut sigs = Vec::new();
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            Some(("v1", v)) => sigs.push(v),
            _ => {}
        }
    }
    let t = t.context("no timestamp in the signature header")?;
    if (now - t).abs() > 300 {
        bail!("timestamp is {} s off; possibly a replay", now - t);
    }
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())?;
    mac.update(format!("{t}.").as_bytes());
    mac.update(body);
    let expected = mac.finalize().into_bytes();
    let ok = sigs.iter().filter_map(|s| hex::decode(s).ok()).any(|s| {
        s.len() == expected.len()
            && s.iter()
                .zip(expected.iter())
                .fold(0, |a, (x, y)| a | (x ^ y))
                == 0
    });
    if !ok {
        bail!("signature doesn't match");
    }
    Ok(())
}

struct Receiver {
    secret: Option<String>,
    status: StatusCode,
}

async fn on_post(
    State(r): State<std::sync::Arc<Receiver>>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, &'static str) {
    let h = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or("-");
    let now = time::OffsetDateTime::now_utc();
    let check = match &r.secret {
        Some(s) => match verify(s, h("floor-signature"), &body, now.unix_timestamp()) {
            Ok(()) => "signature ok".to_owned(),
            Err(e) => format!("BAD SIGNATURE: {e}"),
        },
        None => "signature not checked".to_owned(),
    };
    println!(
        "{} {} delivery {} ({check})",
        when(now),
        h("floor-event"),
        h("floor-delivery")
    );
    match serde_json::from_slice::<Value>(&body) {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(_) => println!("{}", String::from_utf8_lossy(&body)),
    }
    if check.starts_with("BAD") {
        return (StatusCode::UNAUTHORIZED, "bad signature");
    }
    (r.status, "ok")
}

async fn receive(secret: Option<String>, listen: SocketAddr, status: u16) -> anyhow::Result<()> {
    let state = std::sync::Arc::new(Receiver {
        secret,
        status: StatusCode::from_u16(status).context("--status must be an HTTP status")?,
    });
    let app = axum::Router::new()
        .fallback(axum::routing::post(on_post))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("listening on {listen}"))?;
    eprintln!("Listening on http://{listen}/ (any path); Ctrl+C to stop");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_floor_signatures() {
        let header =
            "t=1700000000,v1=9d713ed406bb7076d4123f0dc2c39d2df5c654ed4b0cd56b52c8b4c940bd63ae";
        assert!(verify("key", header, b"{}", 1_700_000_010).is_ok());
        assert!(verify("other", header, b"{}", 1_700_000_010).is_err());
        assert!(verify("key", header, b"{ }", 1_700_000_010).is_err());
        assert!(
            verify("key", header, b"{}", 1_700_009_000).is_err(),
            "too old"
        );
    }
}
