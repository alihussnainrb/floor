//! What a running worker sees: WASI (no files, sockets or environment; standard output and error
//! go to its log), outbound `wasi:http` (private addresses refused unless allowed), and the
//! `inlights:floor` interfaces backed by its project's KV, secrets, realtime hub and queues.

use std::collections::HashMap;
use std::sync::Arc;

use floor::api::Enqueue;
use time::OffsetDateTime;
use uuid::Uuid;
use wasmtime::Engine;
use wasmtime::component::{HasSelf, Linker, ResourceTable};
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView};

use crate::RuntimeState;

wasmtime::component::bindgen!({
    world: "job-worker",
    path: "../../wit",
    imports: { default: async },
    exports: { default: async },
});

pub(crate) use exports::inlights::floor::jobs::Job;
use inlights::floor::log::Level;

/// Longest log line kept, and lines per invocation.
const MAX_LINE: usize = 4096;
const MAX_LINES: usize = 1000;

/// Who is running: the worker, its version and settings.
pub(crate) struct Identity {
    pub project: String,
    pub project_id: Uuid,
    pub worker: String,
    pub vars: Arc<HashMap<String, String>>,
}

pub(crate) struct Ctx {
    pub wasi: WasiCtx,
    pub http: WasiHttpCtx,
    pub table: ResourceTable,
    pub limits: WorkerLimits,
    pub hooks: Hooks,
    pub who: Arc<Identity>,
    pub host: RuntimeState,
    pub logs: Vec<(OffsetDateTime, &'static str, String)>,
    pub stdout: MemoryOutputPipe,
    pub stderr: MemoryOutputPipe,
}

/// A worker's resource limits. `memory_mb` caps all of its linear memories together (a
/// component can have several, each of which would otherwise get the whole allowance), and
/// tables and instances are capped too.
pub(crate) struct WorkerLimits {
    /// Bytes still free for memories to grow into.
    memory_left: usize,
    memory_mb: u32,
}

/// Elements in one table: plenty for real components, not millions.
const MAX_TABLE_ELEMENTS: usize = 100_000;
/// What one table element is charged against the memory budget.
const TABLE_ELEMENT_BYTES: usize = 16;

impl WorkerLimits {
    pub fn new(memory_mb: u32) -> Self {
        Self {
            memory_left: memory_mb.max(1) as usize * 1024 * 1024,
            memory_mb,
        }
    }
}

impl wasmtime::ResourceLimiter for WorkerLimits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let more = desired.saturating_sub(current);
        if more > self.memory_left || maximum.is_some_and(|m| desired > m) {
            wasmtime::bail!("growing memory past the worker's {} MB", self.memory_mb);
        }
        self.memory_left -= more;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        Err(error.context("growing memory failed"))
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE_ELEMENTS || maximum.is_some_and(|m| desired > m) {
            wasmtime::bail!("growing a table past {MAX_TABLE_ELEMENTS} elements");
        }
        // Tables take host memory too (about a pointer per element): they share the budget,
        // so many tables can't add up past `memory_mb`.
        let more = desired
            .saturating_sub(current)
            .saturating_mul(TABLE_ELEMENT_BYTES);
        if more > self.memory_left {
            wasmtime::bail!("growing a table past the worker's {} MB", self.memory_mb);
        }
        self.memory_left -= more;
        Ok(true)
    }

    // Composed components (wac, componentize-js) hold many instances, tables and memories;
    // these counts leave them room while the byte budget above stays the real limit.
    fn instances(&self) -> usize {
        100
    }

    fn tables(&self) -> usize {
        100
    }

    fn memories(&self) -> usize {
        16
    }
}

impl Ctx {
    fn push_log(&mut self, level: &'static str, message: String) {
        if self.logs.len() >= MAX_LINES {
            return;
        }
        let mut message = message;
        if message.len() > MAX_LINE {
            let mut cut = MAX_LINE;
            while !message.is_char_boundary(cut) {
                cut -= 1;
            }
            message.truncate(cut);
            message.push('…');
        }
        self.logs.push((OffsetDateTime::now_utc(), level, message));
    }

    /// Everything logged, standard output and error included, in order of arrival (output
    /// streams last).
    pub fn take_logs(&mut self) -> Vec<(OffsetDateTime, &'static str, String)> {
        for (pipe, level) in [(self.stdout.clone(), "info"), (self.stderr.clone(), "warn")] {
            let bytes = pipe.contents();
            for line in String::from_utf8_lossy(&bytes).lines() {
                if !line.trim().is_empty() {
                    self.push_log(level, line.to_owned());
                }
            }
        }
        std::mem::take(&mut self.logs)
    }
}

impl WasiView for Ctx {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl WasiHttpView for Ctx {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: &mut self.hooks,
        }
    }
}

/// Outbound HTTP: refuse loopback, private, link-local and unspecified addresses unless the
/// runtime allows them, so a worker can't reach floord's internal services.
pub(crate) struct Hooks {
    pub allow_private: bool,
}

/// Largest request body a worker sends, and response body it gets back.
const MAX_SEND: usize = 16 * 1024 * 1024;
const MAX_RECEIVE: usize = 32 * 1024 * 1024;

/// Outbound HTTP for workers: names resolve to public addresses only, and the connection goes
/// to exactly the address that was checked (a second lookup could answer with a private one).
fn outbound() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .dns_resolver(Arc::new(floor_core::net::PublicResolver))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(10))
            .user_agent("Floor-Worker/1")
            .build()
            .expect("the outbound HTTP client builds")
    });
    &CLIENT
}

type Sent = (
    http::Response<wasmtime_wasi_http::WasiBody>,
    Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
);

/// Send a worker's request to the public internet only.
async fn send_public(
    request: http::Request<wasmtime_wasi_http::WasiBody>,
    options: Option<wasmtime_wasi_http::RequestOptions>,
) -> Result<Sent, wasmtime_wasi_http::Error> {
    use http_body_util::BodyExt;
    use wasmtime_wasi_http::Error as E;
    let url = request.uri().to_string();
    if floor_core::net::check_url(&floor_core::net::url_lite::Url(&url)).is_err() {
        return Err(E::DestinationIpProhibited);
    }
    let (parts, body) = request.into_parts();
    let body = http_body_util::Limited::new(body, MAX_SEND)
        .collect()
        .await
        .map_err(|_| E::HttpRequestBodySize(None))?
        .to_bytes();
    let wait = options
        .and_then(|o| o.first_byte_timeout)
        .unwrap_or(std::time::Duration::from_secs(120));
    let sending = outbound()
        .request(parts.method, url)
        .headers(parts.headers)
        .body(body)
        .send();
    let mut res = match tokio::time::timeout(wait, sending).await {
        Err(_) => return Err(E::HttpResponseTimeout),
        Ok(Err(e)) if e.is_timeout() => return Err(E::ConnectionTimeout),
        Ok(Err(e)) if format!("{e:?}").contains("no public internet address") => {
            return Err(E::DestinationIpProhibited);
        }
        Ok(Err(e)) if e.is_connect() => return Err(E::ConnectionRefused),
        Ok(Err(_)) => return Err(E::HttpResponseIncomplete),
        Ok(Ok(r)) => r,
    };
    let status = res.status();
    let headers = std::mem::take(res.headers_mut());
    let mut got = bytes::BytesMut::new();
    loop {
        match tokio::time::timeout(wait, res.chunk()).await {
            Err(_) => return Err(E::HttpResponseTimeout),
            Ok(Err(_)) => return Err(E::HttpResponseIncomplete),
            Ok(Ok(None)) => break,
            Ok(Ok(Some(c))) => {
                if got.len() + c.len() > MAX_RECEIVE {
                    return Err(E::HttpResponseBodySize(None));
                }
                got.extend_from_slice(&c);
            }
        }
    }
    let mut out = http::Response::new(
        http_body_util::Full::new(got.freeze())
            .map_err(|never| match never {})
            .boxed_unsync(),
    );
    *out.status_mut() = status;
    *out.headers_mut() = headers;
    Ok((out, Box::new(async { Ok(()) })))
}

impl WasiHttpHooks for Hooks {
    fn send_request(
        &mut self,
        request: http::Request<wasmtime_wasi_http::WasiBody>,
        options: Option<wasmtime_wasi_http::RequestOptions>,
        fut: Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
    ) -> Box<
        dyn Future<
                Output = Result<
                    (
                        http::Response<wasmtime_wasi_http::WasiBody>,
                        Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
                    ),
                    wasmtime_wasi_http::Error,
                >,
            > + Send,
    > {
        let allow_private = self.allow_private;
        Box::new(async move {
            use http_body_util::BodyExt;
            drop(fut);
            if !allow_private {
                return send_public(request, options).await;
            }
            let (res, io) = wasmtime_wasi_http::default_send_request(request, options).await?;
            Ok((
                res.map(BodyExt::boxed_unsync),
                Box::new(io) as Box<dyn Future<Output = _> + Send>,
            ))
        })
    }
}

/// WASI, `wasi:http` and `inlights:floor`, for every worker.
pub(crate) fn linker(engine: &Engine) -> anyhow::Result<Linker<Ctx>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_async(&mut linker).map_err(crate::wt)?;
    wasmtime_wasi_http::p2::add_only_http_to_linker_async(&mut linker).map_err(crate::wt)?;
    JobWorker::add_to_linker::<Ctx, HasSelf<Ctx>>(&mut linker, |c| c).map_err(crate::wt)?;
    Ok(linker)
}

fn msg(e: floor_core::Error) -> String {
    match e {
        floor_core::Error::Internal(e) => {
            tracing::warn!(error = %e, "worker host call failed");
            "internal error".into()
        }
        other => other.to_string(),
    }
}

impl inlights::floor::log::Host for Ctx {
    async fn write(&mut self, level: Level, message: String) {
        let level = match level {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        };
        self.push_log(level, message);
    }
}

impl inlights::floor::kv::Host for Ctx {
    async fn get(&mut self, key: String) -> Result<Option<Vec<u8>>, String> {
        let Some(data) = &self.host.data else {
            return Err("KV isn't available".into());
        };
        match floor_data::kv::get(data, &self.who.project, &key).await {
            Ok(e) => Ok(Some(e.value)),
            Err(floor_core::Error::NotFound(_)) => Ok(None),
            Err(e) => Err(msg(e)),
        }
    }

    async fn set(&mut self, key: String, value: Vec<u8>, ttl: Option<u64>) -> Result<(), String> {
        let Some(data) = &self.host.data else {
            return Err("KV isn't available".into());
        };
        floor_data::kv::put(
            data,
            &self.who.project,
            &key,
            &value,
            None,
            ttl.map(|t| t.min(i64::MAX as u64) as i64),
        )
        .await
        .map(|_| ())
        .map_err(msg)
    }

    async fn delete(&mut self, key: String) -> Result<(), String> {
        let Some(data) = &self.host.data else {
            return Err("KV isn't available".into());
        };
        floor_data::kv::delete(data, &self.who.project, &key)
            .await
            .map_err(msg)
    }

    async fn keys(&mut self, prefix: String, limit: u32) -> Result<Vec<String>, String> {
        let Some(data) = &self.host.data else {
            return Err("KV isn't available".into());
        };
        let page = floor_data::kv::list(
            data,
            &self.who.project,
            Some(&prefix),
            None,
            Some(i64::from(limit.clamp(1, 1000))),
        )
        .await
        .map_err(msg)?;
        Ok(page.keys.into_iter().map(|k| k.key).collect())
    }
}

impl inlights::floor::config::Host for Ctx {
    async fn get(&mut self, name: String) -> Option<String> {
        if let Some(v) = self.who.vars.get(&name) {
            return Some(v.clone());
        }
        floor_core::secrets::reveal(
            &self.host.db,
            &self.host.secrets,
            self.who.project_id,
            &name,
        )
        .await
        .ok()
        .flatten()
    }

    async fn project(&mut self) -> String {
        self.who.project.clone()
    }

    async fn worker(&mut self) -> String {
        self.who.worker.clone()
    }
}

impl inlights::floor::realtime::Host for Ctx {
    async fn publish(&mut self, channel: String, json: String) -> Result<u32, String> {
        let Some(hub) = &self.host.hub else {
            return Err("realtime isn't available".into());
        };
        if channel
            .strip_prefix("app:")
            .is_none_or(|n| n.is_empty() || n.len() > 100)
        {
            return Err("workers publish on app:<name> channels".into());
        }
        let data: serde_json::Value =
            serde_json::from_str(&json).map_err(|e| format!("the message isn't JSON: {e}"))?;
        Ok(hub.publish(&self.who.project, channel, data) as u32)
    }
}

impl inlights::floor::queue::Host for Ctx {
    async fn enqueue(
        &mut self,
        queue: String,
        json: String,
        delay_secs: Option<u64>,
    ) -> Result<String, String> {
        let Some(jobs) = &self.host.jobs else {
            return Err("queues aren't available".into());
        };
        let payload: serde_json::Value =
            serde_json::from_str(&json).map_err(|e| format!("the payload isn't JSON: {e}"))?;
        floor_jobs::queues::enqueue(
            jobs,
            &self.who.project,
            &queue,
            Enqueue {
                payload,
                delay_secs,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .map(|e| e.job.id.to_string())
        .map_err(msg)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn private_addresses() {
        let private = |a: &str| !floor_core::net::is_public(a.parse().unwrap());
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
        ] {
            assert!(private(a), "{a}");
        }
        for a in ["8.8.8.8", "104.16.1.1", "2606:4700::1"] {
            assert!(!private(a), "{a}");
        }
    }

    /// floor (its worker feature) carries its own copy of the WIT (a published crate can't reach outside
    /// itself); it must be the same contract the runtime serves.
    #[test]
    fn sdk_wit_matches() {
        let here = |p: &str| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(p);
        let runtime = std::fs::read_to_string(here("../../wit/floor.wit")).unwrap();
        let sdk = std::fs::read_to_string(here("../floor/wit/floor.wit")).unwrap();
        assert!(
            runtime.replace(char::from(13), "") == sdk.replace(char::from(13), ""),
            "crates/floor/wit/floor.wit differs from wit/floor.wit: copy it over"
        );
    }
}
