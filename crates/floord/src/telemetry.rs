//! Logs (tracing, to standard output: the journal on a server) and metrics (recorded in
//! memory, sampled into floord's own store every 30 s by `sampler`).

use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::config::{LogConfig, LogFormat};

/// Logs to standard output; under systemd that is the journal, which the console's log explorer
/// reads.
pub fn init_logging(cfg: &LogConfig) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(&cfg.filter));
    // What a customer's SQL says to its client (RAISE WARNING) isn't Floor's log.
    let filter = filter.add_directive(
        "sqlx::postgres::notice=off"
            .parse()
            .expect("a log directive"),
    );
    let registry = tracing_subscriber::registry().with(filter);
    match cfg.format {
        LogFormat::Json => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .flatten_event(true)
                    .with_span_list(false),
            )
            .init(),
        LogFormat::Pretty => registry.with(tracing_subscriber::fmt::layer()).init(),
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

/// Records `floor_http_requests_total` (by method, route and status) and
/// `floor_http_request_duration_seconds` (by route), labelled by the matched route template, not
/// the raw path, to keep the number of series small.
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
    metrics::histogram!("floor_http_request_duration_seconds", "route" => route.clone())
        .record(start.elapsed().as_secs_f64());
    let labels = [("method", method), ("route", route), ("status", status)];
    metrics::counter!("floor_http_requests_total", &labels).increment(1);
    response
}
