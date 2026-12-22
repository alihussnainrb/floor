# Floor architecture

Floor is a shared platform for connected products (access control, traffic, street lights,
parking and more). It is a single-region "mini-Cloudflare" in Rust.
Products keep their domain logic and use Floor for everything every product needs: identity,
devices, firmware updates, data, realtime, video, messaging, observability.

Products stay on their current servers until Floor is ready for them, then move one at a time.

## Processes

```
                      Internet (dashboards, mobile apps, devices, cameras)
                                         │
                ┌────────────────────────┴───────────────────────┐
                │ floord (one Rust binary)                       │
                │  gateway · core · identity · devices · runtime │
                │  db · kv · blob · jobs · realtime · ingest     │
                │  media · notify                                │
                └──┬──────┬──────┬───────┬──────┬───────┬───────┘
                   │      │      │       │      │       │
              Postgres  Valkey  MediaMTX  S3 (R2 / Garage)
            (Timescale,                    │
             PostGIS,
             pgvector)
```

- **floord** holds every Floor module in one process, which keeps memory small (about
  100–200 MB) and deploys simple.
- **Reused daemons**: Postgres, Valkey and MediaMTX. (EMQX was replaced by an MQTT broker
  inside floord; see [mqtt.md](mqtt.md). The routing engine left with maps on 2026-12-07.)
  Floor wraps each with a Rust control plane instead of rewriting it.
- **Portability**: no AWS-only services. Storage is reached through the S3 API and Postgres by
  URL, both set in config, so Floor can move to a Pakistani data centre by restoring a backup
  on a new server and switching DNS.

## Tenancy: projects

Each product is a **project** with a short slug (`sac`, `stc`, `sl`). The slug is the tenancy
key everywhere:

| Resource | Per project |
|---|---|
| Hostnames | Rows in `core.project_hostnames`; the gateway routes by these |
| Database | Its own Postgres database and role |
| MQTT | Topic prefix `<slug>/` |
| Video | MediaMTX path prefix `<slug>/` |
| Object storage | Key prefix `<slug>/` |
| KV | Namespace `<slug>` |
| Secrets | Encrypted rows in `core.secrets` (XChaCha20-Poly1305 under the server master key) |
| Identity | OIDC clients and a role set |
| Webhooks | Endpoints that receive Floor events |

Each module owns one Postgres schema in Floor's own database (`core`, `identity`, `devices`,
`notify`, …). All migrations live in `/migrations`.

### Deleting a project

A project with environments, a database or a cache can't be deleted; those go first, each by
hand. Then its rows go at once, and with them its devices, secrets, addresses and sign-ins. The
rest follows within seconds, in the background (`crates/floord/src/cleanup.rs`): its apps stop and
their folders and variables are removed, its releases, files and unfinished uploads are deleted,
its retained MQTT messages are dropped, and its devices and backends are disconnected.

- What that needs and can't be found by the slug (deployments, unfinished uploads) is written to
  `core.retired_slugs` in the transaction that deletes the project. A pass that fails is tried
  again every minute, and one that a restart cuts off is done over. **Floor itself › Jobs** shows
  how the last one went (`projects.leftovers`).
- It's done once more after an hour, or when the last upload link signed for the project has run
  out: a deploy or an upload may have been under way.
- The slug stays with its team, and can't be used again until the first pass is done.
- What the team used stays on its bill, and the audit log keeps its entries.

## What lives in Floor vs. in each product

| Concern | Floor owns | Product keeps |
|---|---|---|
| Users and login | Accounts, passwords, MFA, sessions, SSO, invites and resets, API keys, service accounts, signing keys (JWKS) | Domain permissions (which junctions a warden sees, which person a SAC user is) |
| Edge devices | Registry, claim and onboarding, device keys and tokens, MQTT/MediaMTX auth, config, commands, presence and health | Device app logic; what the telemetry means |
| Firmware and model updates | Artifact storage, signature check, channels, staged rollout, per-device status | Building and signing firmware in CI; the install mechanism on the device |
| Email, SMS and push | Each project's providers (main and backup), built-in email, templates, queue and retries, bounce list, push devices, message log | What to send and when; its accounts with the providers |

## Identity (`identity`, Phase 1)

**Built (Phase 1a):** organizations (with `floor` seeded for the people who run Floor), Floor accounts,
per-project role sets and one role per user per project, platform operators who sign in to the
console and CLI with email and password (Argon2id; 12-hour sessions, 30 days with "keep me
signed in"; 10 failed attempts lock an email for 15 minutes), one-time invite links (7 days)
and password-reset links (24 hours) that operators copy until email exists, and an account
activity log. The admin API accepts an operator session or the bootstrap admin token.

**Built (Phase 1b):** the OIDC provider below. Products integrate as described in
[docs/oidc.md](oidc.md).

- **Floor is an OIDC provider.** It hosts a login page branded per project. Dashboards and
  Expo apps use the authorization-code flow with PKCE; product backends use client
  credentials.
- **Model.** An **org** is a customer (a city, an authority, a housing society). Users belong to
  orgs through **memberships** that carry roles per project. Each project declares its own
  role set:
  - `sac`: admin, guard, user
  - `stc`: operator, admin, warden
  - `sl`: operator, admin, viewer

  Floor's super admins (operators) reach every org.
- **Separate user groups** get their own OIDC client with its own audience and roles, e.g.
  STS ambulance crews (`stc-responder`).
- **Tokens.**
  - Access tokens are ES256 JWTs valid for 15 minutes, carrying `sub`, `org`, `project`,
    `roles` and `aud`.
  - Refresh tokens rotate and are stored hashed; sessions can be revoked.
  - Products verify tokens offline against `/.well-known/jwks.json`. The `@usefloor/floor`
    (TypeScript) and `floor` (Rust) crates do this in a few lines.
- **Passwords** are argon2id. Existing users are imported with their current hashes
  (bcrypt from STS and street-lights, scrypt from SAC's Better Auth) and upgraded to argon2id
  on their next login, so nobody is forced to reset.
- **API keys** (server, browser and public keys) are stored as SHA-256 hashes and scoped to a
  project.

## Devices, firmware and edge models (`devices`, Phase 1 and Phase 7)

### Onboarding and credentials

Based on street-lights' flow, the most complete of the three products:

1. The device generates a P-256 key pair on first boot.
2. It calls `POST /v1/devices/claim` with its claim code (printed label or QR), public key
   and hardware fingerprint. Floor records it as **pending**.
3. An operator approves it in the product UI (which calls Floor's API), or Floor approves it
   automatically if the claim code was pre-registered for that site.
4. The device signs a short assertion with its private key. Floor answers with a 1-hour
   device token (ES256) whose claims list the MQTT topics and media paths it may use.
5. floord's MQTT broker checks that token itself, and MediaMTX against Floor's JWKS, with the ACL taken from the token,
   so per-product ACL files go away.

Revoking a device stops token renewal and publishes to its `revoke` topic.

### Topics

```
<project>/<device>/status        presence; MQTT last-will sets it offline
<project>/<device>/health        RSSI, uptime, temperature, firmware and model versions
<project>/<device>/state         reported config
<project>/<device>/telemetry     product data (ingest rules route it to Timescale or a worker)
<project>/<device>/events
<project>/<device>/logs
<project>/<device>/config        desired config (retained), set through Floor's API
<project>/<device>/cmd           commands; acknowledgements on cmd/ack
<project>/<device>/ota           update offers; progress on ota/status
<project>/<device>/app/...       anything product-specific
```

Floor keeps desired vs. reported config per device, tracks commands until acknowledged or
timed out, and sends `device.online`, `device.offline` and `device.claimed` events to products
by webhook. Gateways with child nodes (street-lights' LoRa switches) are registered as parent
and children; the radio protocol stays in the product.

### Firmware and model updates

1. Product CI builds and signs as it does today, then runs `floor releases upload`.
   - The signing key stays offline or in CI secrets, never on Floor and never in git.
   - Floor verifies the signature against the public key registered for that device type
     before accepting the artifact.
2. Floor stores the artifact in object storage with its version, SHA-256, size and device type.
3. A **rollout** targets a channel (stable or beta) and can be narrowed by site labels and
   maintenance windows. It advances through rings (for example 5% → 25% → 100%) and pauses
   itself if the failure rate crosses a threshold.
4. Devices get an offer on their `ota` topic, download through a short-lived URL, verify the
   signature, install with their own A/B mechanism (RAUC on the Pi, ESP32 OTA partitions,
   Jetson release bundles) and report progress on `ota/status`.

Edge AI models (ONNX, TensorRT engines, NCNN) are another artifact kind per device type and
roll out the same way. Inference stays on the device; results come back over MQTT.

### On the device

- `floor-agent` (Rust) runs on Linux devices (Jetson, Pi) and handles claim, token refresh,
  the MQTT connection, config, commands and updates (handing installs to RAUC or systemd).
- A small C++ component speaks the same protocol inside the ESP32 firmware.
- Product firmware keeps its own app logic.

## Messaging (`notify`, Phase 4)

One API for every channel:

```
POST /v1/projects/{project}/messages
{
  "channel": "email" | "sms" | "push",
  "to": "ops@example.com" | "+923001234567" | "user:42",
  "template": "visitor_pass", "vars": { … }   (or "subject" and "text"),
  "idempotency_key": "…"
}
→ 202 { "id": "…", "status": "queued" }
```

Floor queues the message and sends it through the project's **provider** for the channel:

- **Email**: SMTP, Resend, Amazon SES or Postmark. A project without one sends through Floor's
  own SMTP relay (`lettre`), from Floor's sending domain, up to a monthly allowance.
- **SMS**: Twilio, Vonage, or the project's own HTTPS endpoint (signed JSON).
- **Push**: Expo, Firebase Cloud Messaging or Apple, by the kind of each device's token.

Email and SMS go through the channel's main provider, then its backup when the main can't be
reached. Settings are stored as JSON; secrets are sealed under the master key and never
returned. A message moves `queued → sent` (push: `→ delivered`), or `failed`, and products get
each change as a `message.status` webhook ([docs/messaging.md](messaging.md),
[docs/push.md](push.md)).

### Email

- Through the project's provider, or Floor's relay as built-in email.
- The relay's domains (Floor's own, or a project's added by a super admin) have SPF, DKIM and
  DMARC; Floor signs with the domain's DKIM key and holds mail until SPF and DKIM pass.
- Templates are HTML plus plain text, in English and Urdu.
- Retries with backoff, and a suppression list for bounces.
- `identity` uses it for invites, password resets and MFA codes.

## Webhooks to products (`webhooks`)

Shared by `devices` (presence and commands today), and `notify` and `identity` as they ship:

- Per-project endpoints with event filters (`device.offline`, `device.*`, or every event).
- Every request is signed: `Floor-Signature: t=<unix>,v1=<hex HMAC-SHA256 of "t.body">`, with
  a secret per endpoint, sealed under the master key.
- 8 attempts with backoff over about 24 hours, then failed until redelivered.
- Delivery log, redeliver and redeliver-all-failed in the console, CLI and API
  ([docs/webhooks.md](webhooks.md)).

## Console

The console (`console/`) is a React + Vite + Tailwind + shadcn app in Floor's theme, built
from the approved "Floor Console" artboards. floord serves the built files at `/` (set
`server.console_dir`), so production stays one process; in development Vite runs on :5173 and
proxies `/v1`, `/healthz` and `/readyz` to floord.

Each section's screens are built in the phase that ships its backend module, so no screen
shows placeholder data; until then the section shows what it will do and which phase brings it.
Operators sign in with their Floor account (email and password); the floord admin token remains as break-glass access.

## Observability

- floord logs JSON to stdout and exposes Prometheus metrics on a private listener
  (`floor_http_requests_total`, `floor_http_request_duration_seconds`, `floor_build_info`).
- Logs are the system journal's (floord's, the apps', every daemon's and container's),
  read by floord when the console asks. Metrics are floord's own: it samples itself, the
  platform's state and the machine every 30 s into Postgres, and answers PromQL. No metrics or
  log server runs.
- **No Docker in production.** The daemons and apps are systemd services; Garage runs on
  Podman, which has no daemon ([server.md](server.md)).
- Alert rules notify through `notify` (SMS, email).

## Phase status

| Phase | Scope | Status |
|---|---|---|
| 0 | Workspace, floord skeleton, `core` (projects, secrets), `floor` CLI, dev compose, CI | Done |
| 0b | Console foundation: Floor's theme, shell, sign-in, Overview, Projects, Secrets; served by floord | Done |
| 1a | `identity`: orgs, users, per-project roles, operator sign-in (console and CLI), invite and reset links, activity log | Done |
| 1b | OIDC provider for products: hosted sign-in, code + PKCE, rotating refresh tokens, client credentials, JWKS; sign-in clients in console and CLI ([docs/oidc.md](oidc.md)) | Done |
| 1c | `devices`: registry, claim codes, approval queue, 1-hour device tokens; EMQX and MediaMTX check them against Floor's JWKS ([docs/devices.md](devices.md)) | Done |
| 2a | `data`: a Postgres database and role per project, a Valkey user per project, service tokens on project routes ([docs/data.md](data.md)) | Done |
| 2b | `kv` (durable, in Postgres) and `blob` (signed URLs and multipart on R2/Garage, usage, lifecycle rules) ([docs/data.md](data.md)) | Done |
| 2c | `jobs`: per-project queues (leases, retries with backoff, long-poll claims), cron in Asia/Karachi time, a log of Floor's own background tasks ([docs/jobs.md](jobs.md)) | Done |
| 2d | Backups with pgBackRest (in the Postgres image, used instead of WAL-G): WAL archived continuously, daily full/differential backups scheduled by floord, encrypted, point-in-time restore, a restore drill script ([docs/backups.md](backups.md)) | Done |
| 3a | `realtime`: floord's MQTT bridge (device presence from EMQX events, reconciled every minute; last seen; health), connection history, one WebSocket/SSE hub with `devices`, `mqtt:` and `app:` channels for users, backends and operators ([docs/realtime.md](realtime.md)) | Done |
| 3b | Device configuration (desired published retained, reported on `state`, compared per setting; republished when the broker restarts) and commands with acks, failures and timeouts | Done |
| 3c | `ingest`: rules that write device messages into a project's own database (table created owned by the project's role, hypertable and retention with TimescaleDB), batched every second, with row and rejection counts ([docs/ingest.md](ingest.md)) | Done |
| 4a | `webhooks`: per-project endpoints and event filters, signed deliveries retried for 24 hours, delivery log and redelivery; device presence and command results go out as events ([docs/webhooks.md](webhooks.md)) | Done |
| 4b | `notify` email: one send API, templates in English and Urdu with versions, DKIM-signed mail through any SMTP relay, sending domains with SPF/DKIM/DMARC checks (mail held until they pass), retries, suppression list, message log, `message.status` webhooks; Messaging console tabs ([docs/messaging.md](messaging.md)) | Done |
| 4c | `notify` messaging through a self-hosted chat-app sidecar, with numbers, warm-up and pacing | Done; retired 2026-12-07 (projects' SMS providers took its place, 4e) |
| 4d | Expo push: devices registered per person by the product's backend, `"channel": "push"` on the same send API (to a person's devices or one token), Expo tickets and receipts per device, devices retired when the app is gone, push templates ([docs/push.md](push.md)) | Done |
| 4e | Providers: each project's email (SMTP, Resend, Amazon SES, Postmark), SMS (Twilio, Vonage, its own endpoint) and push (Expo, Firebase, Apple) services, main and backup for email and SMS, Floor's built-in email with a monthly allowance, phone sign-in codes and ops alerts by SMS; Messages › Providers and Email domains in the console ([docs/messaging.md](messaging.md)) | Done |
| 5 | `gateway` in floord (hyper + rustls; Pingora's rustls backend can't pick certificates per hostname): HTTPS with per-hostname Let's Encrypt certificates (ACME HTTP-01, renewed 30 days ahead; self-signed in development), routes by hostname and path to upstreams, floord, MediaMTX (WHEP) or redirects, MQTTS on 8883 to EMQX, per-client rate limits, access log, recent requests and per-route traffic ([docs/gateway.md](gateway.md)) | Done |
| 6 | `runtime`: workers as WASI 0.2 components on Wasmtime embedded in floord (chosen over Spin): `inlights:floor` WIT (log, KV, config and secrets, realtime, queues, a jobs export), `floor-sdk` for Rust, HTTP through gateway `worker` routes, queue and cron jobs, memory, time and concurrency limits, private addresses refused for outbound HTTP, numbered versions with hot swap and rollback, `floor deploy` from `floor.toml`, invocations and logs kept 7 days | Done; retired 2026-11-16 (product code runs as framework backends, [framework.md](framework.md)) |
| 7a | `media`: cameras over MediaMTX, viewer leases that make on-demand cameras push only while watched (through each device's `media.push` desired config), read-only viewer tokens for WHEP, MediaMTX locked to Floor tokens, live status and bitrate, snapshots through ffmpeg, recording uploaded to blob storage with retention ([docs/media.md](media.md)) | Done |
| 7b | `releases`: firmware and edge models signed in CI with P-256 keys registered per project, uploaded straight to blob storage and verified by Floor (size, SHA-256, signature), rolled out to a device type on stable or beta in rings with soak, auto-pause on a failure share and per-device timeouts, retained offers on `ota` and progress on `ota/status` ([docs/releases.md](releases.md)) | Done |
| 7c | `ai`: an LLM gateway on Rig (Claude by default, any OpenAI-compatible endpoint; project or platform keys, refusal fallbacks, effort), with per-request usage and monthly limits ([docs/ai.md](ai.md)) | Done |
| 8a | Console screens for Workers, Media (live viewing over WHEP with viewer leases) and Releases (rollouts, signing keys) | Done |
| 8b | `ops`: the audit log of every API change, logs (VictoriaLogs, with floord and workers shipping their own lines) and metrics (VictoriaMetrics, node-exporter, platform state gauges) read through floord, PromQL alert rules sent through Floor's messaging and webhooks, Settings with the admin token switch; console Observability and Settings ([docs/observability.md](observability.md)) | Done |
| 8c | The first product on Floor (street-lights) | Deferred |
| 9a | `deploys`: `floor.toml` targets (sites served by floord from blob storage, container apps on Docker with health-checked zero-downtime switches, workers), production from the production branch and a preview per pull request at its own hostname, GitHub Actions signing in with its OIDC token, rollback, promote, per-environment variables, `floor deploy` and a reusable workflow ([docs/deploys.md](deploys.md)) | Done |
| 9b | The Floor GitHub App: a check run per target, GitHub deployments with statuses, one edited comment per pull request with its previews, and its signed webhook removing a closed PR's previews and tracking installations | Done |
| 9d | Wildcard certificates: the gateway serves `*.domain` certificates and issues them over ACME DNS-01 (Cloudflare's API), previews moved to one label under the preview domain so one certificate and one DNS record cover them all | Done |
| 9c | Console Deploys screens: live targets and deployments, a deployment with its history, previews and log (roll back, promote, remove previews), and linked repos with per-environment variables | Done |
| 10a | `maps`: maps in floord with mapsd's v1 API on the maps hostnames: map keys (server, browser, public; sites, rates, usage, rotation), the style with every visible layer drawn (pies, signal heads) and our icons merged into the sprite, basemap tiles read by floord itself (no Martin), things tiles from PostGIS, search and routes forwarded to Photon and a routing engine, layers, things, status, live values, sync and SSE, changes on the owner's realtime hub, the signals layer with relinking, and an operator API | Done; moved out 2026-12-07 (see below) |
| 10b | Maps daemons and data: a routing engine and Photon in compose (the `maps` profile), map data versions fetched from blob storage, unpacked, switched and the daemons restarted from the CLI, `floord maps-import` from mapsd's database (keys keep their hashes), live values from devices over MQTT, and the move from maps.example.com: the maps API on Floor's own hostname under `/maps` (2026-11-16) | Done; moved out 2026-12-07 |
| 10c | Console Map section: the live map of every layer (MapLibre on the maps API with the operator's token, live changes as feature state, search, a thing's live value and history), layers and their style, keys and usage, owners linked to projects, map data versions and the signals | Done; moved out 2026-12-07 |
| 13 | Fewer daemons: place search inside floord on tantivy, from the same Photon dump, with Photon's API (Photon's 1 GB heap gone; moved out with maps 2026-12-07); an MQTT broker inside floord, with device tokens, EMQX-format ACLs, retained messages in Postgres, last will, MQTT over WebSocket and kick-on-revoke ([mqtt.md](mqtt.md)), in place of EMQX; Grafana opt-in | Done |
| 14 | A lean server: floord samples its metrics, the platform's state and the machine (`/proc`, cgroups) into Postgres every 30 s and answers PromQL itself, and the log explorer reads the journal, in place of VictoriaMetrics, VictoriaLogs and the node exporter; Ubuntu's extras off ([observability.md](observability.md), [server.md](server.md)) | Done |

**Maps moved out on 2026-12-07.** Basemap tiles, place search and routes (with their routing
engine) are a product's own backend now, not Floor's. Floor's own map is planned and not built
yet: device positions, a map under Fleet with live status, geofences that fire the rules
engine, and a basemap each project picks (a style URL such as OpenFreeMap, a provider key, or a
Protomaps file in the project's own Files).
