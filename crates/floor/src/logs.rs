//! The backend's log lines: text in a terminal, JSON anywhere else. On a Floor server that is the
//! journal, where the console's Logs page and `floor logs` search the fields: a line a handler
//! writes carries its request's `request_id`, `method` and `route`, and a trigger's its
//! `trigger`.

use std::fmt;
use std::io::IsTerminal;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use http::{HeaderMap, Method};
use tracing::{Event, Level, Span, Subscriber};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::registry::LookupSpan;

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
    let lines = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(std::io::stdout().is_terminal());
    let set = if json {
        // The shape floord's own lines have.
        lines
            .json()
            .flatten_event(true)
            .with_span_list(false)
            .map_event_format(OfCall)
            .try_init()
    } else {
        lines.map_event_format(OfCall).try_init()
    };
    JSON.store(json && set.is_ok(), Ordering::Relaxed);
    if function {
        say_panics();
    }
}

// --- which call a line is from -------------------------------------------------------------------

tokio::task_local! {
    /// The call this task works on, as Floor names it.
    static CALL: Arc<str>;
}

/// The header Floor names a function's call in (docs/functions.md, "Every call").
const CALL_HEADER: &str = "x-floor-call";

/// The call a request to a function is.
pub(crate) fn call_of(headers: &HeaderMap) -> Option<Arc<str>> {
    let id = headers.get(CALL_HEADER)?.to_str().ok()?;
    uuid::Uuid::try_parse(id).ok()?;
    Some(Arc::from(id))
}

/// The call the caller works on. A new task doesn't: pass it on with [`during`].
pub(crate) fn call() -> Option<Arc<str>> {
    CALL.try_with(Clone::clone).ok()
}

/// Runs `f` as part of a call: the lines it writes say so.
pub(crate) async fn during<F: Future>(call: Option<Arc<str>>, f: F) -> F::Output {
    match call {
        Some(c) => CALL.scope(c, f).await,
        None => f.await,
    }
}

/// `text`, each of its lines marked as this call's: Floor takes the mark off and keeps the line
/// with the call.
fn mark(out: &mut impl fmt::Write, call: &str, level: Level, text: &str) -> fmt::Result {
    let level = match level {
        Level::ERROR => "error",
        Level::WARN => "warn",
        Level::INFO => "info",
        _ => "debug",
    };
    text.lines()
        .try_for_each(|l| writeln!(out, "\x1e{call} {level}\x1e{l}"))
}

/// Lines as the format in it writes them, marked with their call.
struct OfCall<F>(F);

impl<S, N, F> FormatEvent<S, N> for OfCall<F>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
    F: FormatEvent<S, N>,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let Some(call) = call() else {
            return self.0.format_event(ctx, writer, event);
        };
        let mut text = String::new();
        self.0.format_event(ctx, Writer::new(&mut text), event)?;
        mark(&mut writer, &call, *event.metadata().level(), &text)
    }
}

/// Has a panic during a call say which, too.
fn say_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let Some(call) = call() else {
            return usual(info);
        };
        let mut text = String::new();
        if mark(&mut text, &call, Level::ERROR, &info.to_string()).is_ok() {
            eprint!("{text}");
        }
    }));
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Clone, Default)]
    struct Out(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Out {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_line_says_which_call_its_from() {
        let out = Out::default();
        let to = out.clone();
        let lines = tracing_subscriber::fmt()
            .with_writer(move || to.clone())
            .without_time()
            .with_target(false)
            .with_ansi(false)
            .map_event_format(OfCall)
            .finish();
        let _here = tracing::subscriber::set_default(lines);

        let id = "01a2b238-da00-7000-8000-000000000001";
        let mut headers = HeaderMap::new();
        headers.insert(CALL_HEADER, "not one".parse().unwrap());
        assert_eq!(call_of(&headers), None);
        headers.insert(CALL_HEADER, id.parse().unwrap());
        tracing::info!("before");
        during(call_of(&headers), async {
            tracing::warn!("lane 2\nis shut");
            // Its own task, as handlers have.
            let inside = during(call(), async { tracing::error!("no gate") });
            inside.await;
        })
        .await;
        tracing::info!("after");
        let said = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        assert_eq!(
            said,
            format!(
                " INFO before\n\x1e{id} warn\x1e WARN lane 2\n\x1e{id} warn\x1eis shut\n\
                 \x1e{id} error\x1eERROR no gate\n INFO after\n"
            )
        );
    }
}
