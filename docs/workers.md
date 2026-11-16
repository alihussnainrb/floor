# Workers

A worker is a project's own code running inside floord as a WebAssembly component (WASI 0.2).
It answers HTTP through a gateway route, takes jobs from one of the project's queues (cron
schedules reach it through a queue), and uses the project's KV, secrets, realtime channels and
queues. Rust is the first language, but anything that builds a WASI 0.2 component can be
deployed.

## Writing one

```toml
# Cargo.toml
[lib]
crate-type = ["cdylib"]

[dependencies]
# The floor crate, its worker part only; "worker-jobs" only if it takes jobs.
floor = { version = "0.3", registry = "floor", default-features = false, features = ["worker-jobs"] }
```

```rust
use floor::worker::http::{Request, Response};
use floor::worker::{config, kv, log, realtime};

struct Api;
impl floor::worker::http::Handler for Api {
    fn handle(req: Request) -> Response {
        log::info(&format!("{} {}", req.method, req.path));
        kv::set("last-path", &req.path).ok();
        realtime::publish("app:activity", r#"{"hit":true}"#).ok();
        Response::text(200, format!("hello from {}", config::project()))
    }
}
floor::http_handler!(Api);

struct Jobs;
impl floor::worker::jobs::Guest for Jobs {
    fn handle(job: floor::worker::jobs::Job) -> Result<(), String> {
        log::info(&format!("job {}: {}", job.id, job.payload));
        Ok(())   // an Err fails this attempt; the queue retries with backoff
    }
}
floor::export_jobs!(Jobs);
```

Build with `rustup target add wasm32-wasip2` once, then
`cargo build --release --target wasm32-wasip2`. A small worker is about 120 KB.
`examples/workers/hello` shows every capability.

| From the SDK | Does |
|---|---|
| `log::{debug,info,warn,error}` | Lines in the worker's log; `println!`/`eprintln!` land there too |
| `kv::{get,set,set_with_ttl,delete,keys}` | The project's durable KV (`floor kv`) |
| `config::get(name)` | The worker's variable, else the project secret of that name |
| `config::{project,worker}` | Who it is |
| `realtime::publish("app:<name>", json)` | Listeners of the project's realtime channel get it |
| `queue::{enqueue,enqueue_in}` | Add a job to one of the project's queues |
| `http::fetch(method, url, headers, body)` | Call another service |

The contract itself is [`wit/floor.wit`](../wit/floor.wit) (`inlights:floor@0.1.0`).

## Deploying

`floor.toml` sits next to the worker's `Cargo.toml`:

```toml
project = "sl"

[[workers]]
name = "fault-alerts"
build = "cargo build --release --target wasm32-wasip2"
wasm = "target/wasm32-wasip2/release/fault_alerts.wasm"
memory_mb = 64
timeout = "10s"
queue = "faults"          # take jobs from this queue

[workers.vars]
API_URL = "https://street-lights.inlights.ai"
```

```bash
floor deploy                      # build, apply settings, upload, go live
floor workers show sl fault-alerts
floor workers activate sl fault-alerts 3   # roll back to version 3
```

- **Checks before storing.** Each upload is compiled and checked before it's stored: it must be
  a component that floord can satisfy, exporting HTTP, jobs or both.
- **Versions.** Each upload becomes the next numbered version and goes live at once (or later,
  with `--no-activate`). Requests already running finish on the version they started with, and
  the last 20 versions are kept.
- **CI.** The project's service clients can deploy as well:
  `POST /v1/projects/{slug}/workers/{name}/versions` with the `.wasm` as the body.

## Triggers

- **HTTP**: a gateway route of kind `worker`:
  ```bash
  floor gateway add street-lights.inlights.ai --project sl --kind worker --worker fault-alerts --path /hooks --strip-prefix
  ```
  The worker gets the path (without the prefix when stripped), query, headers (with
  `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Request-Id`) and body. Floor's own token is never
  passed on. For tests and product backends there's also
  `ANY /v1/projects/{slug}/workers/{name}/invoke/<path>` (`floor workers call`).
- **Jobs**: set `queue` and export `jobs`. floord claims one job per free slot, runs it, and
  completes or fails it. Failed jobs are retried by the queue's backoff.
- **Cron**: a schedule enqueues a job into the worker's queue, e.g.
  `floor cron set sl nightly-report --schedule "0 2 * * *" --queue reports`.

## Limits and safety

Each invocation gets its own sandbox:

- **Memory**: `memory_mb`, default 128, at most `runtime.max_memory_mb`. Running out ends the
  invocation with outcome `memory`.
- **Time**: `timeout_secs`, default 30. The check runs every 10 ms, during which the worker also
  yields so it can't hog floord's threads. Running out ends it with `timeout` (`504` over HTTP).
- **Concurrency**: `concurrency`, default 16. Requests wait up to 5 s for a slot, then get `503`.
- **No files, sockets or environment.** Outbound HTTP can't reach loopback, private or
  link-local addresses (floord's neighbours) unless `runtime.allow_private_http = true`.
- **Error pages.** A worker that traps, panics or runs out of a limit gives the public a plain
  `500` or `504`; the reason is in its invocations and logs.

## Watching

```bash
floor workers list --project sl
floor workers invocations sl fault-alerts --failed
floor workers logs sl fault-alerts --follow
```

- **Invocations** are kept 7 days: trigger, outcome (`ok`, `error`, `timeout`, `memory`, `busy`),
  status, duration and error.
- **Log lines** are kept 7 days and also go to floord's log (target `floor_worker`), so the
  console's log explorer shows them with everything else.
- **Metrics**: `floor_worker_invocations_total{project,worker,trigger,outcome}` and
  `floor_worker_duration_seconds{project,worker}`.

## Configuration

```toml
[runtime]
max_memory_mb = 512
allow_private_http = false
```

## Why Wasmtime inside floord (and not Spin)

Phase 6 started with the planned comparison. Spin would be another daemon with its own trigger
system, configuration and key-value stores, outside Floor's projects, tokens and console.
Embedding Wasmtime (the engine Spin itself uses) keeps workers next to the rest of floord:
- the gateway hands requests to them directly;
- they call Floor's KV, secrets, realtime hub and queues in-process;
- Floor's tenancy applies unchanged;
- deploys are just rows in Postgres, backed up with everything else.

The cost is owning the host code (about 1,500 lines). The WIT contract keeps the guest side
standard.

## Not built yet

- **Triggers**: MQTT topics and device events.
- **Host interfaces**: SQL on the project's database, blob storage, and sending messages through
  `notify`.
- **Languages**: SDKs for languages other than Rust (any WASI 0.2 component works with the WIT
  file today).
- **Console screens**: workers need a design pass; the approved artboards already include
  Workers list and detail.
- **Precompiled components**: floord compiles each active version when it starts (about a
  second for a small worker).
