# Floor

An open platform for connected products: a single-region "mini-Cloudflare" in Rust that
products build on. Floor provides identity, device onboarding and firmware updates, database, cache,
KV, queues, realtime, video, WhatsApp and email, the framework product backends are written
in, logs and metrics, so products
keep only their own domain logic.

See [docs/architecture.md](docs/architecture.md) for the design, and
[docs/oidc.md](docs/oidc.md) for signing products in with Floor accounts,
[docs/devices.md](docs/devices.md) for onboarding devices,
[docs/data.md](docs/data.md) for project databases, caches, KV and files,
[docs/jobs.md](docs/jobs.md) for job queues and cron,
[docs/realtime.md](docs/realtime.md) for realtime channels and device presence,
[docs/ingest.md](docs/ingest.md) for writing device telemetry into project databases,
[docs/webhooks.md](docs/webhooks.md) for signed events to product backends,
[docs/messaging.md](docs/messaging.md) for email, SMS and push and their providers (templates, sending domains, the message log),
[docs/push.md](docs/push.md) for push notifications through Expo, Firebase and Apple,
[docs/gateway.md](docs/gateway.md) for HTTPS, routes, certificates and MQTTS,
[docs/framework.md](docs/framework.md) for writing a product backend with the Floor framework,
[docs/engine.md](docs/engine.md) for how floord runs backends over the Floor link,
[docs/media.md](docs/media.md) for cameras, viewer leases, snapshots and recording,
[docs/releases.md](docs/releases.md) for signed firmware and model rollouts,
[docs/ai.md](docs/ai.md) for hosted models,
[docs/observability.md](docs/observability.md) for logs, metrics, alerts and the audit log,
[docs/deploys.md](docs/deploys.md) for deploys from GitHub (sites, apps and backends, environments such as staging), and
[docs/backups.md](docs/backups.md) for backups and restores.

## Layout

```
crates/floor    floor, the one crate products use: the framework (default), its build step
                (build), the CLI (cli), Floor's API client and types (client, api), the link
                (link) and the .floor file (bundle); floord uses its
                api, link and bundle parts. crates/floor-macros holds its attributes.
crates/core     floor-core: projects, encrypted secrets, errors, migrations
crates/identity floor-identity: orgs, users, roles, sessions, links, OIDC provider
crates/devices  floor-devices: device registry, claim codes, device tokens
crates/data     floor-data: per-project database, cache, KV and blob storage
crates/jobs     floor-jobs: per-project job queues, cron, platform task log
crates/realtime floor-realtime: MQTT bridge, device presence, WebSocket/SSE hub
crates/webhooks floor-webhooks: signed callbacks to products, retries, delivery log
crates/notify   floor-notify: email over SMTP, WhatsApp on Meta's Cloud API, Expo push, templates, message log
crates/floord   floord: the server binary
console         Floor console: React + Vite + Tailwind + shadcn, Floor's theme
migrations      Postgres migrations for every module (one schema per module)
deploy          dev compose and service configs; deploy/server: the production server (systemd + Podman, no Docker)
docs            architecture and runbooks
```

## Install the floor CLI

Linux and macOS:

```bash
curl -fsSL https://usefloor.dev/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://usefloor.dev/install.ps1 | iex
```

No sign-in is needed to install. The installer downloads the newest `floor` from Floor's packages
(`/packages/binaries/floor/`), checks it against that version's `SHA256SUMS`, puts it in
`~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\floor`) and adds that folder to your PATH. Open
a new terminal, run `floor --version`, then `floor login`.

There are builds for Linux (x86_64 and aarch64; glibc 2.35+, so Ubuntu 22.04, Debian 12 or
newer), macOS (Apple silicon) and Windows (x86_64).

- **Upgrade:** run the same command again.
- **A given version** (also to go back to one): `curl -fsSL https://usefloor.dev/install.sh | sh -s -- --version 0.2.0`.
  On Windows, `$env:FLOOR_VERSION = "0.2.0"` first.
- **Remove:** delete the `floor` file (`floor.exe` on Windows).
- **Anything else** (Intel Macs, Alpine and other musl Linux): build it with cargo from
  crates.io: `cargo install usefloor --features cli`, or from git:
  `cargo install --locked --git https://github.com/alihussnainrb/floor --features cli usefloor`.

**Releasing:** three tags, each with its own workflow and GitHub release (docs/packages.md):

- `cli-v0.7.1`: set `version` in `crates/floor/Cargo.toml` and `crates/floor-macros/Cargo.toml`,
  merge, push the tag. `cli-release` builds the four binaries, publishes them to Floor (the
  installers at `/install.sh` and `/install.ps1` download from there), attaches them to the
  GitHub release, and publishes `usefloor-macros` and `usefloor` to crates.io.
- `sdk-v0.4.1`: set `version` in `sdk-ts/package.json` and its CHANGELOG, merge, push the tag.
  `sdk-release` publishes `@usefloor/floor` to npmjs and makes the GitHub release.
- `device-sdk-v0.4.0`: set the version of the device SDKs in the files that
  `device-sdk-release` names, merge, wait for the deploy, push the tag. The workflow attaches the
  Rust, C, ESP-IDF and Arduino files to the GitHub release.

A version with a dash (`cli-v0.7.1-rc.1`) is a prerelease: the installers take it only when
asked for it by version, and npm tags it `next`. Both registries trust the workflows through
GitHub's OIDC (trusted publishing), so no token is kept once each package exists.

## Run it locally

You need Rust (stable), Bun (for the console) and Docker.

1. Start the data plane: Postgres (TimescaleDB, PostGIS, pgvector), Valkey, MediaMTX,
   Garage and Mailpit. Everything binds to 127.0.0.1. floord keeps its own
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
   floor projects create sl --name "Street Lights" --host street-lights.example.com
   ```

   ```bash
   echo s3cret | floor secrets set sl SMTP_PASSWORD
   ```

5. Create your own accounts, so you can stop using the admin token. One for the projects, in
   Floor's own team (it prompts for a password; the admin token's **People › Add a person** does
   the same):

   ```bash
   floor users create --email you@example.com --name "Your Name" --org floor --team-role owner --password
   ```

   And a super user for the admin panel, `http://127.0.0.1:8080/admin/login`, which asks for an
   authenticator app too. This prints a link to choose its password:

   ```bash
   cargo run -p floord -- --config deploy/floord.dev.toml superuser you@example.com --name "Your Name"
   ```

   Then sign in to the console with your email, or point the CLI at your account:

   ```bash
   floor login --email you@example.com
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
| `notify.builtin_monthly` | `FLOORD_NOTIFY__BUILTIN_MONTHLY` | 1000: messages a month each project may send through Floor's built-in email before it adds a provider |
| `notify.push.*` | `FLOORD_NOTIFY__PUSH__EXPO_URL`, `…__ACCESS_TOKEN` | none (push off); see [docs/push.md](docs/push.md) |
| `gateway.http`, `…https`, `…mqtts` | `FLOORD_GATEWAY__HTTP`, `…__HTTPS`, `…__MQTTS` | none (gateway off, API listener only); production `0.0.0.0:80`, `:443`, `:8883`; see [docs/gateway.md](docs/gateway.md) |
| `gateway.media_upstream`, `…mqtt_upstream`, `…floor_upstream` | `FLOORD_GATEWAY__MEDIA_UPSTREAM`, … | none, none, `server.listen`; where `media`, `mqtt` and `floor` routes go |
| `gateway.trusted_proxies`, `…redirect_http`, `…upstream_timeout`, `…mqtt_proxy_protocol` | `FLOORD_GATEWAY__TRUSTED_PROXIES`, … | `[]` (`cloudflare` for Cloudflare's ranges), true, `60s`, true |
| `gateway.acme.*` | `FLOORD_GATEWAY__ACME__CONTACT`, `…__DIRECTORY`, `…__CA_PEM` | none (self-signed certificates); directory defaults to Let's Encrypt |
| `media.*` | `FLOORD_MEDIA__API_URL`, `…__WHEP_BASE`, `…__RTSP_URL`, `…__FFMPEG`, `…__RECORDINGS_DIR`, … | none (media off); see [docs/media.md](docs/media.md) |
| `ai.*` | `FLOORD_AI__ANTHROPIC_API_KEY`, `…__ANTHROPIC_BASE_URL`, `…__OPENAI_API_KEY`, `…__OPENAI_BASE_URL`, `…__DEFAULT_MODEL` (`claude-…`, `anthropic/<model>` or `openai/<model>`; the console's assistant uses it too) | no platform keys (projects bring their own), `claude-opus-5-5`; see [docs/ai.md](docs/ai.md) |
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

To run CI's quick checks before each push (rustfmt and clippy when Rust changed, the console's
typecheck and lint when `console/` changed), turn on the repository's hook once per clone:

```bash
git config core.hooksPath .githooks
```

`git push --no-verify` skips it for one push.

## License

Apache-2.0: see [LICENSE](LICENSE). The console shows device screens with
[noVNC](https://github.com/novnc/noVNC), unchanged, which is under the MPL-2.0.
