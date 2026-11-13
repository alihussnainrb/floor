//! Logs (tracing) and metrics (Prometheus exposition, scraped by VictoriaMetrics).

use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::{LogConfig, LogFormat};

/// Logs to standard output, and to VictoriaLogs when `ship_to` is set. Workers' log lines
/// (target `floor_worker`) go only to VictoriaLogs: they're already in each worker's log.
pub fn init_logging(cfg: &LogConfig, ship_to: Option<&str>) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&cfg.filter));
    let not_workers = filter_fn(|m| m.target() != floor_ops::ship::WORKER_TARGET);
    let ship = ship_to.map(floor_ops::ship::layer);
    let registry = tracing_subscriber::registry().with(filter).with(ship);
    match cfg.format {
        LogFormat::Json => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .flatten_event(true)
                    .with_filter(not_workers),
            )
            .init(),
        LogFormat::Pretty => registry
            .with(tracing_subscriber::fmt::layer().with_filter(not_workers))
            .init(),
    }
}

pub fn init_metrics() -> anyhow::Result<PrometheusHandle> {
    let handle = PrometheusBuilder::new()
        .set_buckets(&[
            0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
        ])?
        .install_recorder()?;
    metrics::gauge!("floor_build_info", "version" => env!("CARGO_PKG_VERSION")).set(1.0);
    Ok(handle)
}

/// Records `floor_http_requests_total` and `floor_http_request_duration_seconds`, labelled by
/// the matched route template (not the raw path) to keep label cardinality bounded.
pub async fn track_http(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = req.method().as_str().to_owned();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".to_owned());
    let response = next.run(req).await;
    let status = response.status().as_u16().to_string();
    let labels = [("method", method), ("route", route), ("status", status)];
    metrics::counter!("floor_http_requests_total", &labels).increment(1);
    metrics::histogram!("floor_http_request_duration_seconds", &labels)
        .record(start.elapsed().as_secs_f64());
    response
}
