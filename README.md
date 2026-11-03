# Floor

The InLights platform: a single-region "mini-Cloudflare" in Rust that every InLights product
builds on. Floor provides identity, device onboarding and firmware updates, database, cache,
KV, queues, realtime, video, WhatsApp and email, Rust workers, logs and metrics, so products
keep only their own domain logic.

See [docs/architecture.md](docs/architecture.md) for the design, and
[docs/oidc.md](docs/oidc.md) for signing products in with InLights accounts, and
[docs/devices.md](docs/devices.md) for onboarding devices.

## Layout

```
crates/api      floor-api: wire types shared by the server and the CLI
crates/core     floor-core: projects, encrypted secrets, errors, migrations
crates/identity floor-identity: orgs, users, roles, sessions, links, OIDC provider
crates/devices  floor-devices: device registry, claim codes, device tokens
crates/floord   floord: the server binary
cli             floor: the command-line tool
console         Floor console: React + Vite + Tailwind + shadcn, InLights theme
migrations      Postgres migrations for every module (one schema per module)
deploy          dev compose, service configs, floord Dockerfile
docs            architecture and runbooks
```

## Run it locally

You need Rust (stable), Bun (for the console) and Docker.

1. Start the data plane: Postgres (TimescaleDB, PostGIS, pgvector), Valkey, EMQX, MediaMTX,
   Garage, Vector, VictoriaMetrics, VictoriaLogs and Grafana. Everything binds to 127.0.0.1.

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
   project.

   ```bash
   echo floor-dev-admin-token-change-me-0000 | cargo run -p floor-cli -- login
   ```

   ```bash
   cargo run -p floor-cli -- projects create sl --name "Street Lights" --host street-lights.inlights.ai
   ```

   ```bash
   echo s3cret | cargo run -p floor-cli -- secrets set sl SMTP_PASSWORD
   ```

5. Create your own operator account, so you can stop using the admin token. Either sign in to
   the console with the admin token and use **Identity → Invite user** (tick *Platform
   operator*), or from the CLI (it prompts for a password):

   ```bash
   cargo run -p floor-cli -- users create --email you@inlights.ai --name "Your Name" --org inlights --operator --password
   ```

   Then sign in to the console with your email, or point the CLI at your account:

   ```bash
   cargo run -p floor-cli -- login --email you@inlights.ai
   ```

6. Optional, once: create the dev S3 bucket and key in Garage.

   ```bash
   sh deploy/garage/init.sh
   ```

Dev endpoints: floord `http://127.0.0.1:8080` (health at `/healthz` and `/readyz`, metrics at
`:9464/metrics`), Grafana `http://127.0.0.1:3000` (admin / floor-dev), EMQX dashboard
`http://127.0.0.1:18083` (admin / floor-dev), S3 `http://127.0.0.1:3900`.

## Configuration

floord reads defaults, then `floord.toml` (or `--config <file>`), then `FLOORD_*` environment
variables, with `__` between sections:

| Setting | Env var | Default |
|---|---|---|
| `server.listen` | `FLOORD_SERVER__LISTEN` | `0.0.0.0:8080` |
| `server.metrics_listen` | `FLOORD_SERVER__METRICS_LISTEN` | `127.0.0.1:9464` |
| `database.url` | `FLOORD_DATABASE__URL` | required |
| `database.run_migrations` | `FLOORD_DATABASE__RUN_MIGRATIONS` | `true` |
| `security.master_key` | `FLOORD_SECURITY__MASTER_KEY` | required; `floord keygen` makes one |
| `security.admin_token` | `FLOORD_SECURITY__ADMIN_TOKEN` | required, 32+ characters |
| `log.format` | `FLOORD_LOG__FORMAT` | `pretty` (`json` in containers) |
| `server.public_url` | `FLOORD_SERVER__PUBLIC_URL` | `http://127.0.0.1:8080`; the OIDC issuer |
| `server.console_dir` | `FLOORD_SERVER__CONSOLE_DIR` | none (the image sets `/usr/share/floor/console`) |

Set production secrets through the environment, never in a committed file.

## Tests

The API tests need a Postgres where the user can create databases. The dev compose one works:

```bash
DATABASE_URL=postgres://floor:floor@localhost:5432/floor cargo test --workspace
```

CI runs `cargo fmt --check`, `cargo clippy -D warnings` and the tests against the same
Postgres image, typechecks, lints and builds the console, then builds the floord container
image (which includes the console).
