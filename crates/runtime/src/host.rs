//! What a running worker sees: WASI (no files, sockets or environment; standard output and error
//! go to its log), outbound `wasi:http` (private addresses refused unless allowed), and the
//! `inlights:floor` interfaces backed by its project's KV, secrets, realtime hub and queues.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use floor_api::Enqueue;
use time::OffsetDateTime;
use uuid::Uuid;
use wasmtime::component::{HasSelf, Linker, ResourceTable};
use wasmtime::{Engine, StoreLimits};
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
    pub limits: StoreLimits,
    pub hooks: Hooks,
    pub who: Arc<Identity>,
    pub host: RuntimeState,
    pub logs: Vec<(OffsetDateTime, &'static str, String)>,
    pub stdout: MemoryOutputPipe,
    pub stderr: MemoryOutputPipe,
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

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64 // CGNAT 100.64/10
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // unique local
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // link local
                || v6.to_ipv4_mapped().is_some_and(|v4| private(IpAddr::V4(v4)))
        }
    }
}

/// Resolve `authority` and check none of its addresses is private.
async fn public_only(authority: &str, https: bool) -> Result<(), wasmtime_wasi_http::Error> {
    let target = if authority.rsplit_once(':').is_some_and(|(h, p)| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && !h.ends_with(':')
    }) {
        authority.to_owned()
    } else {
        format!("{authority}:{}", if https { 443 } else { 80 })
    };
    let addrs =
        tokio::net::lookup_host(target)
            .await
            .map_err(|_| wasmtime_wasi_http::Error::DnsError {
                rcode: None,
                info_code: None,
            })?;
    let mut any = false;
    for a in addrs {
        any = true;
        if private(a.ip()) {
            return Err(wasmtime_wasi_http::Error::DestinationIpProhibited);
        }
    }
    if any {
        Ok(())
    } else {
        Err(wasmtime_wasi_http::Error::DnsError {
            rcode: None,
            info_code: None,
        })
    }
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
            if !allow_private {
                let authority = request
                    .uri()
                    .authority()
                    .map(|a| a.as_str().to_owned())
                    .unwrap_or_default();
                let https = request.uri().scheme_str() == Some("https");
                public_only(&authority, https).await?;
            }
            drop(fut);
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
    use super::*;

    #[test]
    fn private_addresses() {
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
            assert!(private(a.parse().unwrap()), "{a}");
        }
        for a in ["8.8.8.8", "104.16.1.1", "2606:4700::1"] {
            assert!(!private(a.parse().unwrap()), "{a}");
        }
    }
}
