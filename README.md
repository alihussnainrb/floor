# Floor

The InLights platform: a single-region "mini-Cloudflare" in Rust that every InLights product
builds on. Floor provides identity, device onboarding and firmware updates, database, cache,
KV, queues, realtime, video, WhatsApp and email, Rust workers, logs and metrics, so products
keep only their own domain logic.

See [docs/architecture.md](docs/architecture.md) for the design, and
[docs/oidc.md](docs/oidc.md) for signing products in with InLights accounts,
[docs/devices.md](docs/devices.md) for onboarding devices,
[docs/data.md](docs/data.md) for project databases, caches, KV and files,
[docs/jobs.md](docs/jobs.md) for job queues and cron,
[docs/realtime.md](docs/realtime.md) for realtime channels and device presence,
[docs/ingest.md](docs/ingest.md) for writing device telemetry into project databases,
[docs/webhooks.md](docs/webhooks.md) for signed events to product backends,
[docs/messaging.md](docs/messaging.md) for email (templates, sending domains, the message log),
[docs/whatsapp.md](docs/whatsapp.md) for WhatsApp numbers through OpenWA,
[docs/push.md](docs/push.md) for push notifications through Expo,
[docs/gateway.md](docs/gateway.md) for HTTPS, routes, certificates and MQTTS,
[docs/workers.md](docs/workers.md) for workers (WebAssembly components) and `floor deploy`,
[docs/framework.md](docs/framework.md) for writing a product backend with the Floor framework,
[docs/engine.md](docs/engine.md) for how floord runs backends over the Floor link,
[docs/media.md](docs/media.md) for cameras, viewer leases, snapshots and recording,
[docs/releases.md](docs/releases.md) for signed firmware and model rollouts,
[docs/ai.md](docs/ai.md) for hosted models and OCR,
[docs/observability.md](docs/observability.md) for logs, metrics, alerts and the audit log,
[docs/deploys.md](docs/deploys.md) for deploys from GitHub (sites, apps, workers, environments such as staging), and
[docs/backups.md](docs/backups.md) for backups and restores.

## Layout

```
crates/floor    floor, the one crate products use: the framework (default), its build step
                (build), the CLI (cli), Floor's API client and types (client, api), the link
                (link), the .floor file (bundle) and Wasm workers (worker); floord uses its
                api, link and bundle parts. crates/floor-macros holds its attributes.
crates/core     floor-core: projects, encrypted secrets, errors, migrations
crates/identity floor-identity: orgs, users, roles, sessions, links, OIDC provider
crates/devices  floor-devices: device registry, claim codes, device tokens
crates/data     floor-data: per-project database, cache, KV and blob storage
crates/jobs     floor-jobs: per-project job queues, cron, platform task log
crates/realtime floor-realtime: MQTT bridge, device presence, WebSocket/SSE hub
crates/webhooks floor-webhooks: signed callbacks to products, retries, delivery log
crates/notify   floor-notify: email over SMTP, WhatsApp through OpenWA, Expo push, templates, message log
crates/floord   floord: the server binary
console         Floor console: React + Vite + Tailwind + shadcn, InLights theme
migrations      Postgres migrations for every module (one schema per module)
deploy          dev compose and service configs; deploy/server: the production server (systemd + Podman, no Docker)
docs            architecture and runbooks
```

## Install the floor CLI

`floor` is built for Linux (x86_64 and aarch64; glibc 2.35+, so Ubuntu 22.04, Debian 12 or
newer), macOS (Apple silicon) and Windows (x86_64), and published as this repo's GitHub releases
(tags `cli-v*`). The repo is private, so sign in to GitHub first: `gh auth login`, or set
`GH_TOKEN` to a token that can read it.

Linux and macOS:

```bash
gh api repos/inlights3/floor/contents/deploy/install-floor.sh -H "Accept: application/vnd.github.raw" | sh
```

Windows (PowerShell):

```powershell
gh api repos/inlights3/floor/contents/deploy/install-floor.ps1 -H "Accept: application/vnd.github.raw" | Out-String | Invoke-Expression
```

From a checkout it's `sh deploy/install-floor.sh`, or on Windows
`powershell -ExecutionPolicy Bypass -File deploy\install-floor.ps1`.

The installer downloads the newest release, checks it against the release's `SHA256SUMS`, puts
`floor` in `~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\floor`) and adds that folder to
your PATH. Open a new terminal and run `floor --version`.

- **Upgrade:** run the same command again.
- **A given version** (also to go back to one): add `-s -- --version 0.2.0` after `sh`. On
  Windows, pass `-Version 0.2.0` to the script, or set `$env:FLOOR_VERSION = "0.2.0"` before the
  `Invoke-Expression` line.
- **Remove:** delete the `floor` file (`floor.exe` on Windows).
- **Anything else** (Intel Macs, Alpine and other musl Linux): build it with cargo, from
  Floor's registry (set up as in [docs/packages.md](docs/packages.md)):
  `cargo install floor --registry floor --features cli`, or from git:
  `cargo install --locked --git https://github.com/inlights3/floor --features cli floor`.

**Releasing a new version:** the CLI is the `floor` crate's `cli` feature and takes its
version: set `version` in `crates/floor/Cargo.toml`, merge, then push a tag such as
`cli-v0.3.0`. The `cli-release` workflow builds the
four binaries and attaches them, with `SHA256SUMS`, to that tag's release. A version with a dash
(`cli-v0.2.0-rc.1`) is a prerelease, which installers only take when asked for it by name.

## Run it locally

You need Rust (stable), Bun (for the console) and Docker.

1. Start the data plane: Postgres (TimescaleDB, PostGIS, pgvector), Valkey, MediaMTX,
   Garage, Mailpit and OpenWA (WhatsApp). Everything binds to 127.0.0.1. floord keeps its own
   metrics and reads logs from the system journal, so no metrics or log server runs. Production runs none of this in Docker: see
   [docs/server.md](docs/server.md).

   ```bash
   docker compose -f deploy/compose.yml up -d
   ```

2. Run floord with the dev config. It applies migrations on startup.

   ```bash
   cargo run -p floord -- --config deploy/floord.dev.toml
   ```

3. Open the console. Build it once and floord serves it at http://127.0.0.1:8080
   (sign in with the dev admin token from `deploy/floord.dev.toml`):

   ```bash
   cd console && bun install && bun run build
   ```

   For console development, run Vite instead; it hot-reloads at http://127.0.0.1:5173 and
   proxies API calls to floord:

   ```bash
   cd console && bun run dev
   ```

4. Log the CLI in with the dev admin token from `deploy/floord.dev.toml`, then create a
   project. These use the installed `floor` (above); to try this checkout's own CLI, put
   `cargo run -p floor --features cli --` where they say `floor`.

   ```bash
   echo floor-dev-admin-token-change-me-0000 | floor login
   ```

   ```bash
   floor projects create sl --name "Street Lights" --host street-lights.inlights.ai
   ```

   ```bash
   echo s3cret | floor secrets set sl SMTP_PASSWORD
   ```

5. Create your own operator account, so you can stop using the admin token. Either sign in to
   the console with the admin token and use **Floor itself › People › Invite someone** (tick
   *Platform operator*), or from the CLI (it prompts for a password):

   ```bash
   floor users create --email you@inlights.ai --name "Your Name" --org inlights --operator --password
   ```

   Then sign in to the console with your email, or point the CLI at your account:

   ```bash
   floor login --email you@inlights.ai
   ```

6. Once: create the dev bucket in Garage and import floord's dev key (blob storage).

   ```bash
   sh deploy/garage/init.sh
   ```

Dev endpoints: floord `http://127.0.0.1:8080` (health at `/healthz` and `/readyz`), MQTT
`127.0.0.1:1883` (floord's own broker), S3 `http://127.0.0.1:3900`, Mailpit (every email
floord sends in development) `http://127.0.0.1:8025`.

## Configuration

floord reads defaults, then `floord.toml` (or `--config <file>`), then `FLOORD_*` environment
variables, with `__` between sections:

| Setting | Env var | Default |
|---|---|---|
| `server.listen` | `FLOORD_SERVER__LISTEN` | `0.0.0.0:8080` |
| `database.url` | `FLOORD_DATABASE__URL` | required |
| `database.run_migrations` | `FLOORD_DATABASE__RUN_MIGRATIONS` | `true` |
| `security.master_key` | `FLOORD_SECURITY__MASTER_KEY` | required; `floord keygen` makes one |
| `security.admin_token` | `FLOORD_SECURITY__ADMIN_TOKEN` | required, 32+ characters |
| `log.format` | `FLOORD_LOG__FORMAT` | `pretty` (`json` in containers) |
| `server.public_url` | `FLOORD_SERVER__PUBLIC_URL` | `http://127.0.0.1:8080`; the OIDC issuer |
| `server.console_dir` | `FLOORD_SERVER__CONSOLE_DIR` | none (the image sets `/usr/share/floor/console`) |
| `data.postgres_url` | `FLOORD_DATA__POSTGRES_URL` | `database.url`; server for project databases (superuser) |
| `data.postgres_host` | `FLOORD_DATA__POSTGRES_HOST` | the URL's host; what products connect to |
| `data.valkey_url` | `FLOORD_DATA__VALKEY_URL` | none (project caches off) |
| `data.valkey_host` | `FLOORD_DATA__VALKEY_HOST` | the URL's host; what products connect to |
| `mqtt.listen` | `FLOORD_MQTT__LISTEN` | `127.0.0.1:1883`: floord's MQTT broker (see [docs/mqtt.md](docs/mqtt.md)) |
| `notify.smtp_url` | `FLOORD_NOTIFY__SMTP_URL` | none (email off, messages stay queued); see [docs/messaging.md](docs/messaging.md) |
| `notify.relay`, `…spf_include`, `…dmarc_rua`, `…enforce_dns` | `FLOORD_NOTIFY__RELAY`, … | how the relay is shown; the SPF include and DMARC address for suggested records; `enforce_dns` defaults to true |
| `notify.whatsapp.*` | `FLOORD_NOTIFY__WHATSAPP__OPENWA_URL`, `…__API_KEY`, `…__WEBHOOK_SECRET`, `…__CALLBACK_URL` | none (WhatsApp off); see [docs/whatsapp.md](docs/whatsapp.md) |
| `notify.push.*` | `FLOORD_NOTIFY__PUSH__EXPO_URL`, `…__ACCESS_TOKEN` | none (push off); see [docs/push.md](docs/push.md) |
| `gateway.http`, `…https`, `…mqtts` | `FLOORD_GATEWAY__HTTP`, `…__HTTPS`, `…__MQTTS` | none (gateway off, API listener only); production `0.0.0.0:80`, `:443`, `:8883`; see [docs/gateway.md](docs/gateway.md) |
| `gateway.media_upstream`, `…mqtt_upstream`, `…floor_upstream` | `FLOORD_GATEWAY__MEDIA_UPSTREAM`, … | none, none, `server.listen`; where `media`, `mqtt` and `floor` routes go |
| `gateway.trusted_proxies`, `…redirect_http`, `…upstream_timeout`, `…mqtt_proxy_protocol` | `FLOORD_GATEWAY__TRUSTED_PROXIES`, … | `[]` (`cloudflare` for Cloudflare's ranges), true, `60s`, true |
| `gateway.acme.*` | `FLOORD_GATEWAY__ACME__CONTACT`, `…__DIRECTORY`, `…__CA_PEM` | none (self-signed certificates); directory defaults to Let's Encrypt |
| `runtime.max_memory_mb`, `…allow_private_http` | `FLOORD_RUNTIME__MAX_MEMORY_MB`, `…__ALLOW_PRIVATE_HTTP` | `512`, false; see [docs/workers.md](docs/workers.md) |
| `media.*` | `FLOORD_MEDIA__API_URL`, `…__WHEP_BASE`, `…__RTSP_URL`, `…__FFMPEG`, `…__RECORDINGS_DIR`, … | none (media off); see [docs/media.md](docs/media.md) |
| `ai.*` | `FLOORD_AI__ANTHROPIC_API_KEY`, `…__OPENAI_API_KEY`, `…__OPENAI_BASE_URL`, `…__DEFAULT_MODEL`, `…__OCR_URL`, `…__OCR_TOKEN` | no platform keys (projects bring their own), `claude-opus-5-5`, OCR off; see [docs/ai.md](docs/ai.md) |
| `observability.metrics_days` | `FLOORD_OBSERVABILITY__METRICS_DAYS` | `7`; see [docs/observability.md](docs/observability.md) |
| `alerts.*` | `FLOORD_ALERTS__PROJECT`, `…__WHATSAPP_TO`, `…__EMAIL_TO`, `…__EMAIL_CRITICAL_ONLY`, `…__EVERY` | console and webhooks only, critical-only email, `30s` |
| `deploys.*` | `FLOORD_DEPLOYS__PREVIEW_DOMAIN`, `…__SCHEME`, `…__APPS`, `…__APPS_DIR`, `…__RELEASES_DIR`, `…__GITHUB_AUDIENCE`, `…__GITHUB_APP__APP_ID`, `…__GITHUB_APP__PRIVATE_KEY_FILE`, `…__GITHUB_APP__WEBHOOK_SECRET` | `https`, apps on 127.0.0.1, `server.public_url`; see [docs/deploys.md](docs/deploys.md) |
| `data.backups.repository` | `FLOORD_DATA__BACKUPS__REPOSITORY` | none (backups off); shown in the console, see [docs/backups.md](docs/backups.md) |
| `data.blob.*` | `FLOORD_DATA__BLOB__ENDPOINT`, `…__BUCKET`, `…__ACCESS_KEY_ID`, `…__SECRET_ACCESS_KEY`, `…__REGION`, `…__PUBLIC_ENDPOINT`, `…__PROVIDER` | none (blob storage off); see [docs/data.md](docs/data.md) |

Set production secrets through the environment, never in a committed file.

## Tests

The API tests need a Postgres superuser (they create databases and roles) and, for the cache
tests, Valkey's admin user. The dev compose ones work:

```bash
DATABASE_URL=postgres://floor:floor@127.0.0.1:5432/floor \
VALKEY_URL=redis://:floor-dev@127.0.0.1:6379 \
S3_ENDPOINT=http://127.0.0.1:3900 S3_REGION=garage S3_BUCKET=floor-dev \
S3_ACCESS_KEY_ID=GKf1007de7f1007de7f1007de7 \
S3_SECRET_ACCESS_KEY=f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7 \
cargo test --workspace
```

Use `127.0.0.1`, not `localhost`: on Windows `localhost` tries IPv6 first and every new
connection waits about 2 seconds for that to fail. Without `VALKEY_URL` the cache tests skip, and without `S3_*` the blob tests skip (run
`sh deploy/garage/init.sh` once for the dev bucket and key).

CI runs `cargo fmt --check`, `cargo clippy -D warnings` and the tests against the same
Postgres image, typechecks, lints and builds the console, then builds the floord container
image (which includes the console).
