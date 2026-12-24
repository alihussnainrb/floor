//! The backend's log lines: text in a terminal, JSON anywhere else. On a Floor server that is the
//! journal, where the console's Logs page and `floor logs` search the fields: a line a handler
//! writes carries its request's `request_id`, `method` and `route`, and a trigger's its
//! `trigger`.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

use http::Method;
use tracing::Span;

/// Whether lines are JSON, so that fields are worth adding. In a terminal they'd only be noise.
static JSON: AtomicBool = AtomicBool::new(false);

/// Reads `FLOOR_LOG` (the filter) and `FLOOR_LOG_FORMAT` (`json` or `text`). A `function`'s lines
/// are shown to people as they're printed, so they're text unless asked otherwise.
pub(crate) fn init(function: bool) {
    let filter = std::env::var("FLOOR_LOG").unwrap_or_else(|_| "info,sqlx=warn".into());
    let json = match std::env::var("FLOOR_LOG_FORMAT").as_deref() {
        Ok("json") => true,
        Ok("text") => false,
        _ => !function && !std::io::stdout().is_terminal(),
    };
    let lines = tracing_subscriber::fmt().with_env_filter(filter);
    let set = if json {
        // The shape floord's own lines have.
        lines
            .json()
            .flatten_event(true)
            .with_span_list(false)
            .try_init()
    } else {
        lines.with_ansi(std::io::stdout().is_terminal()).try_init()
    };
    JSON.store(json && set.is_ok(), Ordering::Relaxed);
}

fn json() -> bool {
    JSON.load(Ordering::Relaxed)
}

/// What a request's own lines carry. At the error level, so that no filter drops it.
pub(crate) fn request_span(request_id: &str, method: &Method, route: &str) -> Span {
    if json() {
        tracing::error_span!("request", request_id, %method, route)
    } else {
        Span::none()
    }
}

/// What a trigger's own lines carry: `mqtt gates/7/state`, `job notify (attempt 1)`.
pub(crate) fn trigger_span(trigger: &str) -> Span {
    if json() {
        tracing::error_span!("trigger", trigger)
    } else {
        Span::none()
    }
}

/// A request's line, once it's answered. One that failed is a warning, next to the error that
/// says why.
pub(crate) fn request(
    request_id: &str,
    method: &Method,
    path: &str,
    route: Option<&str>,
    status: u16,
    ms: f64,
) {
    if !json() {
        tracing::info!(target: "floor::request", "{method} {path} {status} {ms:.1} ms");
    } else if status >= 500 {
        tracing::warn!(target: "floor::request", request_id, %method, path, route, status, ms = tenths(ms), "{method} {path} {status}");
    } else {
        tracing::info!(target: "floor::request", request_id, %method, path, route, status, ms = tenths(ms), "{method} {path} {status}");
    }
}

/// A trigger's line, once its handler is done.
pub(crate) fn trigger(trigger: &str, result: &Result<(), String>, ms: f64) {
    match result {
        Ok(()) if json() => {
            tracing::info!(target: "floor::trigger", trigger, ms = tenths(ms), "{trigger} ok");
        }
        Ok(()) => tracing::info!(target: "floor::trigger", "{trigger} ok {ms:.1} ms"),
        Err(e) if json() => {
            tracing::warn!(target: "floor::trigger", trigger, ms = tenths(ms), "{trigger} failed: {e}");
        }
        Err(e) => tracing::warn!(target: "floor::trigger", "{trigger} failed {ms:.1} ms: {e}"),
    }
}

fn tenths(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}
