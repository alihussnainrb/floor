//! Running a worker: one store per invocation, with memory and time limits, for an HTTP request
//! or a queue job; then what happened goes to the records.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bytes::Bytes;
use floor::api::{Claim, ClaimedJob, FailJob, Lease};
use floor_gateway::{BoxError, ProxyBody};
use http_body_util::{BodyExt, Full};
use hyper::body::Body;
use time::OffsetDateTime;
use tokio::sync::OwnedSemaphorePermit;
use uuid::Uuid;
use wasmtime::{Store, Trap, UpdateDeadline};
use wasmtime_wasi::WasiCtx;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi_http::WasiHttpView;
use wasmtime_wasi_http::p2::bindings::http::types::Scheme;

use crate::host::{Ctx, Hooks, Job};
use crate::records::Record;
use crate::{Loaded, RuntimeState};

/// How long a request waits for a free slot before `503`.
const QUEUE_WAIT: Duration = Duration::from_secs(5);
/// Longest error text kept.
const MAX_ERROR: usize = 2000;

pub(crate) fn plain(status: u16, msg: &str) -> http::Response<ProxyBody> {
    let mut r = http::Response::new(
        Full::new(Bytes::from(format!("{msg}\n")))
            .map_err(|e| match e {})
            .boxed_unsync(),
    );
    *r.status_mut() =
        http::StatusCode::from_u16(status).unwrap_or(http::StatusCode::INTERNAL_SERVER_ERROR);
    r.headers_mut().insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    r
}

fn new_store(state: &RuntimeState, l: &Loaded) -> Store<Ctx> {
    let stdout = MemoryOutputPipe::new(64 * 1024);
    let stderr = MemoryOutputPipe::new(64 * 1024);
    let wasi = WasiCtx::builder()
        .stdout(stdout.clone())
        .stderr(stderr.clone())
        .build();
    let limits = crate::host::WorkerLimits::new(u32::try_from(l.memory_mb).unwrap_or(1));
    let ctx = Ctx {
        wasi,
        http: wasmtime_wasi_http::WasiHttpCtx::new(),
        table: wasmtime::component::ResourceTable::new(),
        limits,
        hooks: Hooks {
            allow_private: state.config.allow_private_http,
        },
        who: l.who.clone(),
        host: state.clone(),
        logs: Vec::new(),
        stdout,
        stderr,
    };
    let mut store = Store::new(&state.engine, ctx);
    store.limiter(|c| &mut c.limits);
    let deadline = Instant::now() + l.timeout;
    store.set_epoch_deadline(1);
    store.epoch_deadline_callback(move |_| {
        if Instant::now() >= deadline {
            Ok(UpdateDeadline::Interrupt)
        } else {
            Ok(UpdateDeadline::Yield(1))
        }
    });
    store
}

/// The wall-clock limit for one invocation: its timeout and a moment to finish up.
fn hard_limit(l: &Loaded) -> Duration {
    l.timeout + Duration::from_secs(2)
}

/// `timeout`, `memory` or `error`, with a message.
fn classify(l: &Loaded, e: &wasmtime::Error) -> (&'static str, String) {
    if e.downcast_ref::<Trap>() == Some(&Trap::Interrupt) {
        return (
            "timeout",
            format!("ran longer than {} s", l.timeout.as_secs()),
        );
    }
    let text = format!("{e:#}");
    if text.contains("growing memory") {
        return (
            "memory",
            format!("needed more than {} MB of memory", l.memory_mb),
        );
    }
    let mut text = text;
    if text.len() > MAX_ERROR {
        let mut cut = MAX_ERROR;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    ("error", text)
}

#[allow(clippy::too_many_arguments)]
fn record(
    state: &RuntimeState,
    l: &Loaded,
    id: Uuid,
    trigger: &'static str,
    outcome: &'static str,
    status: Option<i32>,
    started_at: OffsetDateTime,
    started: Instant,
    error: Option<String>,
    detail: String,
    logs: Vec<(OffsetDateTime, &'static str, String)>,
) {
    Record {
        id,
        worker_id: l.id,
        project: l.who.project.clone(),
        worker: l.who.worker.clone(),
        version: l.version,
        trigger,
        outcome,
        status,
        duration_ms: started.elapsed().as_millis() as i64,
        error,
        detail,
        started_at,
        logs,
    }
    .emit(&state.sink);
}

/// Serve one HTTP request with the worker's `wasi:http/incoming-handler`.
pub(crate) async fn http<B>(
    state: &RuntimeState,
    l: Arc<Loaded>,
    trigger: &'static str,
    https: bool,
    req: http::Request<B>,
) -> http::Response<ProxyBody>
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<wasmtime_wasi_http::Error>,
{
    let Some(pre) = l.http.clone() else {
        return plain(
            404,
            &format!("The worker {} doesn't serve HTTP.", l.who.worker),
        );
    };
    let id = Uuid::now_v7();
    let started_at = OffsetDateTime::now_utc();
    let started = Instant::now();
    let detail = format!("{} {}", req.method(), req.uri().path());
    let permit = match tokio::time::timeout(QUEUE_WAIT, l.permits.clone().acquire_owned()).await {
        Ok(Ok(p)) => p,
        _ => {
            record(
                state,
                &l,
                id,
                trigger,
                "busy",
                Some(503),
                started_at,
                started,
                Some("every slot was busy for 5 s".into()),
                detail,
                vec![],
            );
            return plain(503, "The worker is busy; try again shortly.");
        }
    };
    let mut store = new_store(state, &l);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let scheme = if https { Scheme::Https } else { Scheme::Http };
    let prepared = (|| {
        let r = store.data_mut().http().new_incoming_request(scheme, req)?;
        let o = store.data_mut().http().new_response_outparam(tx)?;
        Ok::<_, wasmtime::Error>((r, o))
    })();
    let (incoming, out) = match prepared {
        Ok(x) => x,
        Err(e) => {
            record(
                state,
                &l,
                id,
                trigger,
                "error",
                Some(400),
                started_at,
                started,
                Some(format!("{e:#}")),
                detail,
                vec![],
            );
            return plain(400, "Malformed request.");
        }
    };
    let limit = hard_limit(&l);
    let task = tokio::spawn(async move {
        // Epoch interruption stops guest code only while it runs; time waiting in a host call
        // (a sleep, outbound HTTP, KV) counts here too, and the store goes when time is up.
        let result = match tokio::time::timeout(limit, async {
            let proxy = pre.instantiate_async(&mut store).await?;
            proxy
                .wasi_http_incoming_handler()
                .call_handle(&mut store, incoming, out)
                .await
        })
        .await
        {
            Ok(r) => r,
            Err(_) => Err(wasmtime::Error::from(Trap::Interrupt)),
        };
        let logs = store.data_mut().take_logs();
        (result, logs)
    });
    let finish = |state: RuntimeState,
                  l: Arc<Loaded>,
                  task: tokio::task::JoinHandle<(wasmtime::Result<()>, Vec<_>)>,
                  status: Option<i32>,
                  permit: OwnedSemaphorePermit,
                  detail: String| async move {
        let (outcome, error, logs) = match task.await {
            Ok((Ok(()), logs)) => ("ok", None, logs),
            Ok((Err(e), logs)) => {
                let (o, m) = classify(&l, &e);
                (o, Some(m), logs)
            }
            Err(e) => (
                "error",
                Some(format!("the invocation task failed: {e}")),
                vec![],
            ),
        };
        record(
            &state,
            &l,
            id,
            trigger,
            outcome,
            status,
            started_at,
            started,
            error.clone(),
            detail,
            logs,
        );
        drop(permit);
        (outcome, error)
    };
    match rx.await {
        Ok(Ok(resp)) => {
            let status = Some(i32::from(resp.status().as_u16()));
            // The body may still be streaming; the record is written when the worker returns.
            tokio::spawn(finish(
                state.clone(),
                l.clone(),
                task,
                status,
                permit,
                detail,
            ));
            resp.map(|b| b.map_err(|e| Box::new(e) as BoxError).boxed_unsync())
        }
        Ok(Err(code)) => {
            let (_, error) =
                finish(state.clone(), l.clone(), task, Some(500), permit, detail).await;
            tracing::debug!(?code, ?error, "worker answered with an error code");
            failure(trigger, 500, "The worker failed.", error)
        }
        Err(_) => {
            let (outcome, error) =
                finish(state.clone(), l.clone(), task, None, permit, detail).await;
            let error =
                error.or_else(|| Some("the worker returned without sending a response".into()));
            match outcome {
                "timeout" => failure(trigger, 504, "The worker took too long.", error),
                _ => failure(trigger, 500, "The worker failed.", error),
            }
        }
    }
}

/// An error page: the reason is shown to API callers (`invoke`), not to the public.
fn failure(
    trigger: &str,
    status: u16,
    public: &str,
    error: Option<String>,
) -> http::Response<ProxyBody> {
    match (trigger, error) {
        ("invoke", Some(e)) => plain(status, &format!("{public} {e}")),
        _ => plain(status, public),
    }
}

/// Take jobs from the worker's queue while this version is the active one.
pub(crate) fn spawn_queue(state: RuntimeState, l: Arc<Loaded>) {
    let (Some(jobs), Some(queue)) = (state.jobs.clone(), l.queue.clone()) else {
        return;
    };
    tokio::spawn(async move {
        let lease = (l.timeout.as_secs() + 30).clamp(5, 3600) as u32;
        while !l.retired.load(Ordering::Relaxed) {
            let Ok(permit) = l.permits.clone().acquire_owned().await else {
                return;
            };
            let claimed = floor_jobs::queues::claim(
                &jobs,
                &l.who.project,
                &queue,
                Claim {
                    limit: Some(1),
                    lease_secs: Some(lease),
                    wait_secs: Some(20),
                },
            )
            .await;
            match claimed {
                Ok(list) => {
                    if let Some(job) = list.into_iter().next() {
                        tokio::spawn(run_job(state.clone(), l.clone(), jobs.clone(), job, permit));
                    }
                }
                Err(e) => {
                    tracing::warn!(project = %l.who.project, worker = %l.who.worker, %queue, error = %e, "claiming jobs failed");
                    drop(permit);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    });
}

async fn run_job(
    state: RuntimeState,
    l: Arc<Loaded>,
    jobs: floor_jobs::JobsState,
    job: ClaimedJob,
    permit: OwnedSemaphorePermit,
) {
    let Some(pre) = l.jobs.clone() else { return };
    let id = Uuid::now_v7();
    let started_at = OffsetDateTime::now_utc();
    let started = Instant::now();
    let mut store = new_store(&state, &l);
    let input = Job {
        id: job.id.to_string(),
        queue: job.queue.clone(),
        payload: job.payload.to_string(),
        attempt: job.attempt.max(0) as u32,
    };
    let result = match tokio::time::timeout(hard_limit(&l), async {
        let w = pre.instantiate_async(&mut store).await?;
        w.inlights_floor_jobs()
            .call_handle(&mut store, &input)
            .await
    })
    .await
    {
        Ok(r) => r,
        // Past its time, waiting in a host call: stopped, so it can't run on past its lease and
        // be claimed (and run) a second time.
        Err(_) => Err(wasmtime::Error::from(Trap::Interrupt)),
    };
    let logs = store.data_mut().take_logs();
    drop(store);
    let (outcome, error) = match &result {
        Ok(Ok(())) => ("ok", None),
        Ok(Err(m)) => ("error", Some(m.clone())),
        Err(e) => {
            let (o, m) = classify(&l, e);
            (o, Some(m))
        }
    };
    let settled = match &error {
        None => floor_jobs::queues::complete(
            &jobs,
            &l.who.project,
            job.id,
            Lease {
                lease_token: job.lease_token,
                lease_secs: None,
            },
        )
        .await
        .map(|_| ()),
        Some(e) => floor_jobs::queues::fail(
            &jobs,
            &l.who.project,
            job.id,
            FailJob {
                lease_token: job.lease_token,
                error: e.clone(),
                retry_in_secs: None,
            },
        )
        .await
        .map(|_| ()),
    };
    if let Err(e) = settled {
        tracing::warn!(job = %job.id, error = %e, "settling a worker's job failed");
    }
    record(
        &state,
        &l,
        id,
        "job",
        outcome,
        None,
        started_at,
        started,
        error,
        format!("job {} · {} · attempt {}", job.id, job.queue, job.attempt),
        logs,
    );
    drop(permit);
}
