---
title: "What Floor is"
description: "What Floor gives a product, what you write, and what Floor runs for you."
---

Floor is the open-source IoT platform. Connect devices over MQTT, watch them live, roll out updates in stages and get alerts. The backend behind them is included: each **project** can have its own Postgres database, user accounts, file storage, key-value store, and job queues. Use realtime channels to update your app, and send notifications by email, SMS, or push. Floor also manages access to AI models.

You write your backend in Rust, or in TypeScript or Rust as [functions](/docs/build/functions) that run only when there's something to do. You choose how to build your frontend. Floor runs the code and the services your project uses.

This page explains the parts. To start building, go to [Install](/docs/start/install), then [Build your first backend](/docs/start/first-backend).

## A backend is one Rust crate

A product's backend is one Rust crate that uses the `floor` crate. Its files say what it does:

```text
gate/
├── Cargo.toml              floor, serde, serde_json, sqlx
├── build.rs                fn main() { floor::build::generate(); }
├── src/lib.rs              floor::app!();
├── src/main.rs             fn main() -> std::process::ExitCode { floor::run(gate::app()) }
├── api/visits/index.rs     GET /api/visits
├── api/visits/[id].rs      GET /api/visits/{id}
├── api/gates/[lane]/open.rs  POST /api/gates/{lane}/open
├── on/mqtt/events.rs       #[mqtt("+/events")]: plate reads from the gate's devices
├── jobs/sweep.rs           #[every("30s")]: close visits with a missed exit
├── permissions.rs          which roles may do what
├── channels.rs             realtime channels the dashboard listens to
└── db/migrations/          0001_gate.sql …
```

- **Routes** are files in `api/`. The file's path is the URL path.
- **Triggers** are files in `on/` and `jobs/`: MQTT messages, device events, ticks, cron schedules, queue jobs.
- **Migrations** are SQL and Rust files in `db/migrations/`.

A handler is a plain `async fn`. It takes `Cx` first, the handle to the project's database and Floor's services:

```rust
// api/gates/[lane]/open.rs  →  POST /api/gates/{lane}/open
use floor::prelude::*;

#[post(can = "gates:open")]
pub async fn post(cx: Cx, Path(lane): Path<i64>) -> Result<Json<String>> {
    let device: String = sqlx::query_scalar("select device from lanes where id = $1 and organization = $2")
        .bind(lane)
        .bind(cx.org()?)
        .fetch_optional(cx.db())
        .await?
        .or_not_found()?;
    let command = cx.command(&device, "open_gate", &serde_json::json!({ "lane": lane })).await?;
    Ok(Json(command))
}
```

Every route says who may call it. `can = "gates:open"` lets in the roles that `permissions.rs` allows to open gates; anyone else gets a 403 before the handler runs.

## What Floor does with it

floord is Floor's server. It runs your backend as a native process and connects to it over the **Floor link**. Through the link, floord:

- **feeds it triggers:** MQTT messages on its filters, device events, ticks, cron runs and queue jobs, each delivered at least once;
- **checks callers' tokens:** a request's bearer token must be Floor's, unexpired, and for this project;
- **answers its calls:** realtime publishes, device commands, KV, queues, secrets, messages, signed file URLs and AI, always for its own project only;
- **swaps versions:** a new version starts next to the old one, takes over when it's ready, and the old one finishes what it was doing.

HTTP reaches the backend through Floor's gateway, on a hostname and path the project owns (`gate.example.com/api`).

## The pieces you use

| Piece | What it is |
|---|---|
| The `floor` crate | The framework your backend depends on, `usefloor` on crates.io |
| The `floor` CLI | Makes backends, runs them while you edit, tests and deploys them, and manages projects |
| The console | `app.usefloor.dev`: projects, deployments, devices, logs, tokens |
| The dashboard client | A typed TypeScript client the backend writes for its dashboard, so the two can't drift |

A backend that stays up is written in Rust, and its dashboards and apps talk to it through the generated TypeScript client. Functions are in TypeScript or Rust. TypeScript functions don't generate a client yet.

## Or as functions

Functions have the same kinds of files: routes in `api/`, event handlers in `on/` and `jobs/`, SQL in `db/migrations/`. Floor starts them in a sandbox when a request or an event comes, and stops them when they're quiet. [Functions](/docs/build/functions) says how to write them, what differs from a backend, and what isn't released yet.

## How a change ships

1. You edit with `floor dev` running: it rebuilds and restarts the backend on every save, against a development project on Floor.
2. `floor test` runs the backend's tests against a real Postgres and a fake Floor.
3. A push to a linked branch deploys it. Floor runs the migrations, starts the new version, waits for its health path, then switches traffic to it. A failed migration or a version that doesn't start leaves the old one serving.

See [The dev loop](/docs/build/dev-loop), [Testing](/docs/build/testing) and [Deploy](/docs/ship/deploy).
