//! `floor gateway`: routes (hostname and path → upstream, floord, MediaMTX, MQTT or a redirect),
//! TLS certificates, and the recent requests through the gateway.

use std::time::Duration;

use clap::{Subcommand, ValueEnum};
use floor::api::{
    Certificate, CertificateStatus, CreateRoute, GatewayOverview, GatewayRequest, GatewayRoute,
    RouteKind, UpdateRoute,
};
use reqwest::Method;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Clone, Copy, ValueEnum)]
pub enum Kind {
    /// A product's backend servers (--upstream, repeatable).
    Upstream,
    /// floord itself: API, console, sign-in.
    Floor,
    /// MediaMTX WHEP playback.
    Media,
    /// MQTT over TLS on the MQTTS port.
    Mqtt,
    /// A permanent redirect (--redirect-to).
    Redirect,
    /// A worker of the project (--worker).
    Worker,
}

impl From<Kind> for RouteKind {
    fn from(k: Kind) -> Self {
        match k {
            Kind::Upstream => RouteKind::Upstream,
            Kind::Floor => RouteKind::Floor,
            Kind::Media => RouteKind::Media,
            Kind::Mqtt => RouteKind::Mqtt,
            Kind::Redirect => RouteKind::Redirect,
            Kind::Worker => RouteKind::Worker,
        }
    }
}

#[derive(Subcommand)]
pub enum GatewayCmd {
    /// Listeners, certificate mode and totals.
    Status,
    /// Routes, of one project or all.
    Routes {
        #[arg(long)]
        project: Option<String>,
    },
    /// Add a route.
    Add {
        hostname: String,
        #[arg(long, value_enum, default_value = "upstream")]
        kind: Kind,
        /// The project the hostname belongs to; omit for Floor's own hostnames.
        #[arg(long)]
        project: Option<String>,
        /// `http://10.0.0.5:3000`; repeat for several (requests take turns).
        #[arg(long = "upstream")]
        upstreams: Vec<String>,
        #[arg(long, default_value = "/")]
        path: String,
        /// Remove the path prefix before passing the request on.
        #[arg(long)]
        strip_prefix: bool,
        #[arg(long)]
        redirect_to: Option<String>,
        /// For --kind worker: the worker's name.
        #[arg(long)]
        worker: Option<String>,
        /// Requests per minute from one client address.
        #[arg(long)]
        rate_limit: Option<i32>,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Change a route.
    Update {
        id: String,
        /// Replaces the list; repeat for several.
        #[arg(long = "upstream")]
        upstreams: Option<Vec<String>>,
        #[arg(long)]
        redirect_to: Option<String>,
        #[arg(long, action = clap::ArgAction::Set)]
        strip_prefix: Option<bool>,
        /// 0 removes the limit.
        #[arg(long)]
        rate_limit: Option<i32>,
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: Option<bool>,
        #[arg(long)]
        note: Option<String>,
    },
    Remove {
        id: String,
    },
    /// TLS certificates of routed hostnames.
    Certs,
    /// Request a certificate now (renew early, or retry after fixing DNS).
    Renew {
        hostname: String,
    },
    /// Recent requests, newest first.
    Logs {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        project: Option<String>,
        /// Only 4xx and 5xx.
        #[arg(long)]
        errors: bool,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Keep printing new requests.
        #[arg(long, short)]
        follow: bool,
    },
}

fn when(t: time::OffsetDateTime) -> String {
    t.format(&Rfc3339).unwrap_or_default()
}

fn kind_name(k: RouteKind) -> &'static str {
    match k {
        RouteKind::Upstream => "upstream",
        RouteKind::Floor => "floor",
        RouteKind::Media => "media",
        RouteKind::Mqtt => "mqtt",
        RouteKind::Redirect => "redirect",
        RouteKind::Worker => "worker",
    }
}

fn target(r: &GatewayRoute) -> String {
    match r.kind {
        RouteKind::Upstream => r
            .upstreams
            .iter()
            .map(|u| {
                if r.healthy.contains(u) {
                    u.clone()
                } else {
                    format!("{u} (down)")
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
        RouteKind::Floor => "floord".into(),
        RouteKind::Media => "MediaMTX".into(),
        RouteKind::Mqtt => "floord's MQTT broker".into(),
        RouteKind::Redirect => r.redirect_to.clone().unwrap_or_default(),
        RouteKind::Worker => format!("worker {}", r.worker.as_deref().unwrap_or("?")),
    }
}

fn print_route(r: &GatewayRoute) {
    println!(
        "{} {}{} → {} ({}){}",
        r.id,
        r.hostname,
        if r.path_prefix == "/" {
            ""
        } else {
            &r.path_prefix
        },
        target(r),
        kind_name(r.kind),
        r.problem
            .as_ref()
            .map(|p| format!(" — not serving: {p}"))
            .unwrap_or_default()
    );
}

fn print_request(r: &GatewayRequest) {
    println!(
        "{} {} {} {}{} {} {}ms {}B {} {}",
        when(r.at),
        r.client,
        r.method,
        r.hostname,
        r.path,
        r.status,
        r.duration_ms,
        r.bytes_out,
        r.upstream.as_deref().unwrap_or("-"),
        r.request_id
    );
}

pub async fn gateway(client: &Client, cmd: GatewayCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        GatewayCmd::Status => {
            let o: GatewayOverview = client.get("/v1/gateway").await?;
            if json {
                return print_json(&o);
            }
            if !o.enabled {
                println!("The gateway is off (no [gateway] listeners in floord's config).");
            }
            let on = |a: &Option<String>| a.clone().unwrap_or_else(|| "off".into());
            println!("HTTP     {}", on(&o.http));
            println!("HTTPS    {}", on(&o.https));
            println!("MQTTS    {} ({} open)", on(&o.mqtts), o.mqtt_connections);
            println!(
                "Certs    {}",
                match &o.acme_directory {
                    Some(d) => format!("ACME · {d}"),
                    None => "self-signed (development)".into(),
                }
            );
            println!(
                "Routes   {} on {} hostnames · certificates {} active, {} failing, {} expiring",
                o.routes,
                o.hostnames,
                o.certificates_active,
                o.certificates_failing,
                o.certificates_expiring
            );
            println!(
                "24 h     {} requests, {} errors",
                o.requests_24h, o.errors_24h
            );
        }
        GatewayCmd::Routes { project } => {
            let path = match &project {
                Some(p) => format!("/v1/gateway/routes?project={p}"),
                None => "/v1/gateway/routes".into(),
            };
            let list: Vec<GatewayRoute> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 7]> = list
                .iter()
                .map(|r| {
                    [
                        r.id.to_string(),
                        format!(
                            "{}{}",
                            r.hostname,
                            if r.path_prefix == "/" {
                                ""
                            } else {
                                &r.path_prefix
                            }
                        ),
                        r.project.clone().unwrap_or_else(|| "floor".into()),
                        kind_name(r.kind).into(),
                        target(r),
                        r.rate_limit
                            .map(|n| format!("{n}/min"))
                            .unwrap_or_else(|| "-".into()),
                        if !r.enabled {
                            "off".into()
                        } else if let Some(p) = &r.problem {
                            format!("not serving: {p}")
                        } else {
                            format!("{} req, {} err (24 h)", r.requests_24h, r.errors_24h)
                        },
                    ]
                })
                .collect();
            print_table(
                ["ID", "HOST", "PROJECT", "KIND", "TO", "LIMIT", "STATE"],
                &rows,
            );
        }
        GatewayCmd::Add {
            hostname,
            kind,
            project,
            upstreams,
            path,
            strip_prefix,
            redirect_to,
            worker,
            rate_limit,
            note,
        } => {
            let r: GatewayRoute = client
                .call(
                    Method::POST,
                    "/v1/gateway/routes",
                    &CreateRoute {
                        hostname,
                        path_prefix: path,
                        project,
                        kind: kind.into(),
                        upstreams,
                        redirect_to,
                        worker,
                        strip_prefix,
                        rate_limit,
                        note,
                    },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            print_route(&r);
        }
        GatewayCmd::Update {
            id,
            upstreams,
            redirect_to,
            strip_prefix,
            rate_limit,
            enabled,
            note,
        } => {
            let r: GatewayRoute = client
                .call(
                    Method::PATCH,
                    &format!("/v1/gateway/routes/{id}"),
                    &UpdateRoute {
                        upstreams,
                        worker: None,
                        redirect_to,
                        strip_prefix,
                        rate_limit,
                        enabled,
                        note,
                    },
                )
                .await?;
            if json {
                return print_json(&r);
            }
            print_route(&r);
        }
        GatewayCmd::Remove { id } => {
            client
                .no_content::<()>(Method::DELETE, &format!("/v1/gateway/routes/{id}"), None)
                .await?;
            println!("Removed {id}");
        }
        GatewayCmd::Certs => {
            let list: Vec<Certificate> = client.get("/v1/gateway/certificates").await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|c| {
                    [
                        c.hostname.clone(),
                        match c.status {
                            CertificateStatus::Pending => "pending",
                            CertificateStatus::Issuing => "issuing",
                            CertificateStatus::Active => "active",
                            CertificateStatus::Failed => "failed",
                            CertificateStatus::Expired => "expired",
                        }
                        .into(),
                        c.issuer.clone().unwrap_or_else(|| "-".into()),
                        c.not_after.map(when).unwrap_or_else(|| "-".into()),
                        match (&c.last_error, c.routes) {
                            (_, 0) => "no route uses it".into(),
                            (Some(e), _) => format!(
                                "{e} (retry {})",
                                c.next_attempt_at.map(when).unwrap_or_default()
                            ),
                            (None, _) => format!(
                                "renews {}",
                                c.next_attempt_at.map(when).unwrap_or_default()
                            ),
                        },
                    ]
                })
                .collect();
            print_table(["HOSTNAME", "STATUS", "ISSUER", "EXPIRES", "NEXT"], &rows);
        }
        GatewayCmd::Renew { hostname } => {
            client
                .no_content::<()>(
                    Method::POST,
                    &format!("/v1/gateway/certificates/{hostname}/renew"),
                    None,
                )
                .await?;
            println!("Requesting a new certificate for {hostname}; see `floor gateway certs`.");
        }
        GatewayCmd::Logs {
            host,
            project,
            errors,
            limit,
            follow,
        } => {
            let mut query = vec![format!("limit={}", limit.min(1000))];
            if let Some(h) = &host {
                query.push(format!("host={h}"));
            }
            if let Some(p) = &project {
                query.push(format!("project={p}"));
            }
            if errors {
                query.push("errors=true".into());
            }
            let path = format!("/v1/gateway/requests?{}", query.join("&"));
            let list: Vec<GatewayRequest> = client.get(&path).await?;
            if json && !follow {
                return print_json(&list);
            }
            for r in list.iter().rev() {
                print_request(r);
            }
            if !follow {
                return Ok(());
            }
            let mut last = list.first().map(|r| r.request_id.clone());
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let list: Vec<GatewayRequest> = client.get(&path).await?;
                let new: Vec<&GatewayRequest> = list
                    .iter()
                    .take_while(|r| last.as_ref() != Some(&r.request_id))
                    .collect();
                for r in new.iter().rev() {
                    print_request(r);
                }
                if let Some(r) = list.first() {
                    last = Some(r.request_id.clone());
                }
            }
        }
    }
    Ok(())
}
