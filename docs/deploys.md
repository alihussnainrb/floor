# Deploys from GitHub

A repo says what it ships in `floor.toml`, and its GitHub Actions run deploys it. A push to the
production branch deploys production; each pull request gets a preview at its own hostname,
removed when the PR closes. CI signs in with GitHub's OIDC token, so repos hold no Floor secret.

Three kinds of target:

| Kind | What Floor runs | How it's served |
|---|---|---|
| `site` | The built files (an SPA, a dashboard), stored in blob storage | floord itself, behind a gateway route for the hostname |
| `app` | A container image CI built and pushed | Podman on the Floor server (any engine with Docker's API), behind a gateway route to the container |
| `worker` | A WebAssembly component | The workers runtime; a gateway route if it has a hostname |

## floor.toml

```toml
project = "sl"

[[sites]]
name = "dashboard"
build = "bun install --frozen-lockfile && bun run build"   # run by `floor deploy` unless --skip-build
dir = "web/dist"
hostname = "dashboard.street-lights.inlights.ai"           # one of the project's hostnames
spa = true                                                 # unknown paths get index.html

[[apps]]
name = "api"
image = "ghcr.io/inlights/sl-api:${COMMIT}"                # or --image api=… in CI
port = 3000
health = "/health"                                         # must answer below 500 to go live
hostname = "api.street-lights.inlights.ai"
memory_mb = 256

[[workers]]
name = "fault-alerts"
build = "cargo build --release --target wasm32-wasip2"
wasm = "target/wasm32-wasip2/release/fault_alerts.wasm"
hostname = "hooks.street-lights.inlights.ai"               # optional
memory_mb = 64
timeout = "10s"
queue = "faults"
```

## Setting a repo up

1. Add the production hostnames to the project: Projects, or `floor projects update`.
2. Link the repo to the project:
   ```bash
   floor deployments link sl inlights/street-lights --branch main
   ```
3. Call Floor's reusable workflow
   ([deploy/github/floor-deploy.yml](../deploy/github/floor-deploy.yml)) from the repo:
   ```yaml
   on:
     push: { branches: [main] }
     pull_request: { types: [opened, synchronize, reopened, closed] }
   jobs:
     floor:
       uses: inlights/workflows/.github/workflows/floor-deploy.yml@main
       with:
         floor-url: https://floor.inlights.ai
         build: bun install --frozen-lockfile && bun run build
   ```
4. **Apps:** build and push the image in an earlier job, then pass it with
   `images: api=ghcr.io/inlights/sl-api:${{ github.sha }}`. If the registry is private, give
   floord credentials under `[gateway.acme.dns]                         # wildcard certificate for previews (DNS-01)
provider = "cloudflare"
api_token = "…"                            # Zone:DNS:Edit on the preview domain's zone

[[deploys.registries]]`.

From a laptop, the same command deploys with your own sign-in:

```bash
floor deploy                  # production
floor deploy --preview 12     # pull request 12's preview
```

## How a deploy goes

1. **CI announces a deployment** (`POST /v1/projects/{slug}/deployments`) with its target,
   environment, commit, branch, message, author and run URL.
2. **It uploads what it built:**
   - a site's files as one `.tar.gz` (`PUT …/{id}/site`);
   - a worker's component (`PUT …/{id}/worker`);
   - an app's image reference (`POST …/{id}/image`).
3. **Floor makes it live:**
   - **Sites:** the files go to blob storage under `deploys/<id>/`, and the hostname switches to
     them at once.
   - **Workers:** the component becomes the worker's new version.
   - **Apps:** Floor pulls the image and starts a new container next to the old one. Once it
     answers its health path, the route switches to it and the old container stops, so a deploy
     drops no requests. An app that doesn't answer within 90 s fails, and the deployment's log
     shows the container's last lines.
4. **The deployment's log** (`GET …/{id}`) records each step. `floor deploy` prints it as it
   goes.

Apps get the project's variables for their environment as environment variables, plus `PORT`,
`FLOOR_PROJECT`, `FLOOR_ENVIRONMENT` and `FLOOR_DEPLOYMENT`.

## Previews

- **Where they live:** a pull request's targets are served at
  `<target>-<project>-pr-<n>.<deploys.preview_domain>`, e.g.
  `dashboard-sl-pr-12.preview.inlights.ai`. Every preview is one label under the preview
  domain, so one wildcard DNS record and one wildcard certificate cover them all.
- **DNS and certificates:** point one wildcard DNS record (`*.preview.inlights.ai`) at the
  server.
  - The gateway holds a wildcard certificate for the preview domain, issued by Let's Encrypt over
    DNS-01: floord writes the `_acme-challenge` TXT record through Cloudflare's API, then removes
    it.
  - Give floord a Cloudflare token allowed `Zone:DNS:Edit` on that zone (`[gateway.acme.dns]`,
    below).
  - Without DNS-01, each preview hostname gets its own certificate over HTTP-01 instead, a
    minute after it first appears.
  - In dev the wildcard is self-signed.
- **What previews get:** the `preview` and `all` variables, never `production` ones.
- **Workers:** a preview runs as its own worker, `<name>-pr-<n>`.
- **When the PR closes:** CI calls `floor deploy --close`. The routes, hostnames, containers and
  preview workers go, and stored files are deleted unless a promoted deployment still uses them.

## In the console

Everything here is on the project's own pages (`/p/<slug>`):

- **Code › Deploys:** what's live per target (and which production deploy failed), then every
  deployment, filterable by environment.
- **A deployment's page:**
  - its details and production history, with roll back and "serve again";
  - the target's open previews, with promote and remove;
  - its deploy log, updated as it runs.
- **Settings › General › Repository:** link and unlink the project's repository, and see whether
  the GitHub App reaches it.
- **Settings › Variables and secrets:** the variables its deploys get, per environment, and the
  secrets its workers read. Secret values are never shown again.
- **New project** (from the project switcher): make a project and link its repository in one go.

## Rollback and promote

```bash
floor deployments list sl
floor deployments rollback sl <deployment>     # serve an earlier ready one again
floor deployments promote sl <preview>         # the preview's files, image or component to production
floor deployments retire sl <target>           # stop serving it everywhere; history stays
```

## The Floor GitHub App

With the App installed, every deployment made from a linked repo's CI reports back to GitHub:

- **A check run** per target on the commit, `Floor · <target>`. It stays in progress until the
  deployment is live, then succeeds (linking to it) or fails with its log.
- **A GitHub deployment** with statuses, so production and each preview show under the repo's
  Environments. A preview's goes inactive when it's removed.
- **One comment per pull request** listing each target's preview, its status and commit. It is
  edited as they change, never posted twice.

When a pull request closes, the App's webhook removes its previews, so the workflow's
`remove-preview` job is only a fallback. Reporting is best effort: GitHub being down never
fails a deploy.

**Setting it up (once):** in the InLights organization's settings, make a GitHub App:

1. **Webhook:** URL `https://floor.inlights.ai/v1/github/webhook`, with a random secret.
2. **Permissions:**
   - Checks: write;
   - Deployments: write;
   - Issues: write (PR comments);
   - Pull requests: read;
   - Metadata: read.
3. **Events:** Pull request, Installation, Installation repositories.
4. **Key:** generate a private key and give floord the App id, the key and the secret
   (below).
5. **Install** it on the product repos.

floord finds each repo's installation on its own and keeps it up to date from the webhook.

## Who may deploy

- **The token exchange:** GitHub Actions asks GitHub for an OIDC token with floord's public URL
  as its audience, and trades it at `POST /v1/deploy-tokens/github`. floord checks:
  - GitHub's signature, the issuer, the audience and the expiry;
  - that the repository is linked to the project.
- **The deploy token** it gets back lasts an hour and opens only deploy routes.
  - A push or manual run on the production branch may deploy production.
  - Anything else, a pull request included, may only deploy previews.
- **Others:**
  - Operators and the admin token can do everything.
  - A project's service tokens can deploy to it.
  - Linking repos and setting variables is for operators.

## Variables

```bash
floor deployments set-var sl API_URL https://api.street-lights.inlights.ai --env production
floor deployments set-var sl DB_PASSWORD … --env production --secret
floor deployments vars sl
```

- **Environments:** `production`, `preview` or `all`; an environment's own value wins over `all`.
- **Storage:** values are sealed under the master key. Secret ones are never shown again.
- **When they apply:** on an app's next deploy.

## Configuration

```toml
[deploys]
preview_domain = "preview.inlights.ai"     # unset: previews are off
scheme = "https"
docker_network = "floor_default"           # floord in compose: apps on its network, by name
apps = true                                # run apps on the container engine
github_audience = "https://floor.inlights.ai"   # default server.public_url

[deploys.github_app]
app_id = 123456
private_key_file = "/etc/floor/github-app.pem"   # or private_key = "-----BEGIN RSA PRIVATE KEY-----…"
webhook_secret = "…"
# api_url = "https://api.github.com"

[gateway.acme.dns]                         # wildcard certificate for previews (DNS-01)
provider = "cloudflare"
api_token = "…"                            # Zone:DNS:Edit on the preview domain's zone

[[deploys.registries]]
server = "ghcr.io"
username = "inlights-bot"
password = "…"                             # a read-only package token
```

floord runs apps through a container engine's Docker-compatible API:

```toml
[containers]
socket = "unix:///run/podman/podman.sock"   # unset: Podman's socket if there is one, else Docker's
```

- **On a server** it's Podman ([server.md](server.md#containers)). Its API starts when floord
  connects, and each app is published on 127.0.0.1.
- **In development** it's Docker's socket or Docker Desktop's pipe.
- **floord in compose:** mount the socket and set `docker_network`, so the gateway reaches
  apps by container name.

## API

| Route | Who | What |
|---|---|---|
| `POST /v1/deploy-tokens/github` | anyone with a GitHub OIDC token | Trade it for a deploy token |
| `POST /v1/github/webhook` | GitHub (signed with the App's secret) | Pull requests closing, installations |
| `POST /v1/projects/{slug}/deployments` | deployers | Announce a deployment |
| `PUT …/deployments/{id}/site`, `…/worker`, `POST …/image` | deployers | What it ships |
| `GET /v1/projects/{slug}/deployments[/{id}]` | deployers | History, one with its log |
| `POST …/deployments/{id}/promote`, `…/activate` | deployers (production) | Promote a preview, roll back |
| `DELETE /v1/projects/{slug}/previews/{pr}` | deployers | Remove a pull request's previews |
| `DELETE /v1/projects/{slug}/targets/{name}` | operators | Retire a target |
| `GET/POST /v1/projects/{slug}/repos`, `DELETE …/repos/{owner}/{name}` | operators | Linked repos |
| `GET /v1/projects/{slug}/deploy-variables`, `PUT/DELETE …/{env}/{name}` | operators | Variables |
| `GET /v1/deployments`, `GET /v1/repos` | operators | Everything |

## Not built yet

- **Building inside Floor.** CI builds everything.
- **A released `floor` binary.** The workflow installs the CLI with cargo for now.
