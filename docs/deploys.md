# Deploys from GitHub

A repo says what it ships in `floor.toml`, and its GitHub Actions run deploys it. Each push
deploys the environment its branch is linked to: `main` to production, `staging` to a staging
environment, and so on. Pull requests don't deploy (one server can't run a copy per pull request).
CI signs in with GitHub's OIDC token, so repos hold no Floor secret.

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

1. Add the production hostnames to the project: its Settings › General, or
   `floor projects update`.
2. Link the repo to the project, with the branch that deploys production:
   ```bash
   floor deployments link sl inlights/street-lights --branch main
   ```
3. **Other environments** (optional): add one, then link its branch. In the console it's one step
   (Settings › Environments); from the CLI:
   ```bash
   floor projects add-env sl staging                                  # makes sl-staging
   floor deployments link sl-staging inlights/street-lights --branch staging
   ```
4. Call Floor's reusable workflow
   ([deploy/github/floor-deploy.yml](../deploy/github/floor-deploy.yml)) from the repo, on a
   push to any linked branch:
   ```yaml
   on:
     push: { branches: [main, staging] }
     workflow_dispatch:
   jobs:
     floor:
       uses: inlights/workflows/.github/workflows/floor-deploy.yml@main
       with:
         floor-url: https://floor.inlights.ai
         build: bun install --frozen-lockfile && bun run build
   ```
5. **The floor CLI:** the workflow downloads the released `floor` binary (the newest one;
   pin it with `floor-version: 0.2.0`). Floor's repo is private, so give the job a token that can
   read it: a fine-grained token with *Contents: read* on `inlights3/floor` (or a GitHub App's),
   kept as an org or repo secret and passed as `floor-token`:
   ```yaml
       uses: inlights/workflows/.github/workflows/floor-deploy.yml@main
       with:
         floor-url: https://floor.inlights.ai
       secrets:
         floor-token: ${{ secrets.FLOOR_CLI_TOKEN }}
   ```
   Without it, the download fails with "no floor CLI release". To build the CLI from source
   instead (minutes slower), set `floor-cli: https://github.com/inlights3/floor`.
6. **Apps:** build and push the image in an earlier job, then pass it with
   `images: api=ghcr.io/inlights/sl-api:${{ github.sha }}`. If the registry is private, give
   floord credentials under `[[deploys.registries]]`.

From a laptop, the same command deploys with your own sign-in (install `floor` as the
[README](../README.md#install-the-floor-cli) says; run the installer again to upgrade):

```bash
floor deploy                  # production
floor deploy --env staging    # the staging environment (sl-staging)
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

Apps get their environment's variables as environment variables, plus `PORT`,
`FLOOR_PROJECT` (e.g. `sl-staging`), `FLOOR_ENVIRONMENT` (`production`, `staging`) and
`FLOOR_DEPLOYMENT`.

## Environments

- **What one is:** a project of its own under the main one: `sl-staging` for `sl`'s staging. So
  it has its own database, key-value, files, queues, device topics (`sl-staging/…`), camera
  paths, secrets, people and sign-in apps, and nothing in it touches production.
- **Its branch:** each environment is linked to one branch of the repository, and a push to that
  branch deploys it. A branch deploys one environment only.
- **Its addresses:** made with the environment, each of the project's addresses as
  `<environment>.<address>` (`staging.dashboard.street-lights.inlights.ai`). floor.toml names
  production's addresses; in an environment each target is served at its own instead. Point the
  DNS at the server, and the gateway gets the certificates.
- **What it costs:** an environment runs only what it deploys: its apps' containers and its
  workers. Delete one you don't need (delete its database and cache first).
- **Deleting the project:** its environments go first.

Pull-request previews are gone. Previews deployed before stay until their pull request closes
(the App's webhook removes them) or `floor deployments remove-preview`.

## In the console

Everything here is on the project's own pages (`/p/<slug>`):

- **The environment picker** beside the project: production, then each environment, each with
  its own pages. An environment's pages carry a striped strip across the top.
- **Settings › Environments:** add one (its name and branch), see what each deploys from and
  where, and delete one.
- **Code › Deploys:** what's live per target (and which deploy failed), then every deployment.
- **A deployment's page:** its details and history, with roll back and "serve again", and its
  deploy log, updated as it runs.
- **Settings › General › Repository:** link and unlink the project's repository, and see whether
  the GitHub App reaches it.
- **Settings › Variables and secrets:** the variables its deploys get, per environment, and the
  secrets its workers read. Secret values are never shown again.
- **New project** (from the project switcher): make a project and link its repository in one go.

## Rollback and promote

```bash
floor deployments list sl
floor deployments rollback sl <deployment>     # serve an earlier ready one again
floor deployments retire sl <target>           # stop serving it everywhere; history stays
```

## The Floor GitHub App

With the App installed, every deployment made from a linked repo's CI reports back to GitHub:

- **A check run** per target on the commit, `Floor · <target>`. It stays in progress until the
  deployment is live, then succeeds (linking to it) or fails with its log.
- **A GitHub deployment** with statuses, so production and each environment show under the
  repo's Environments, by name (`Staging (dashboard)`).

Reporting is best effort: GitHub being down never fails a deploy.

**Setting it up (once):** in the InLights organization's settings, make a GitHub App:

1. **Webhook:** URL `https://floor.inlights.ai/v1/github/webhook`, with a random secret.
2. **Permissions:**
   - Checks: write;
   - Deployments: write;
   - Metadata: read.
3. **Events:** Installation, Installation repositories (and Pull request, while old previews
   remain).
4. **Key:** generate a private key and give floord the App id, the key and the secret
   (below).
5. **Install** it on the product repos.

floord finds each repo's installation on its own and keeps it up to date from the webhook.

**New project** lists the repositories each installation can read, newest push first: which
have a `floor.toml` on their default branch, and which of their branches already deploy to
which environments. Picking one fills in the repository and its branch. Without the App, the
page says how to add it and takes a typed `owner/name` instead.

## Who may deploy

- **The token exchange:** GitHub Actions asks GitHub for an OIDC token with floord's public URL
  as its audience, and trades it at `POST /v1/deploy-tokens/github`. floord checks:
  - GitHub's signature, the issuer, the audience and the expiry;
  - that it's a push or a manual run on a branch linked to the project or one of its
    environments; pull requests and other branches get nothing.
- **The deploy token** it gets back lasts an hour, opens only deploy routes, and is for the
  environment the branch is linked to (`sl-staging` for `staging`) and nothing else.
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

- **Per environment:** each environment is a project of its own, so it has its own variables:
  `floor deployments set-var sl-staging API_URL https://staging-api…`. (`production`,
  `preview` and `all` remain for the old previews; set `all` or `production`.)
- **Storage:** values are sealed under the master key. Secret ones are never shown again.
- **When they apply:** on an app's next deploy.

## Configuration

```toml
[deploys]
scheme = "https"
docker_network = "floor_default"           # floord in compose: apps on its network, by name
apps = true                                # run apps on the container engine
github_audience = "https://floor.inlights.ai"   # default server.public_url

[deploys.github_app]
app_id = 123456
private_key_file = "/etc/floor/github-app.pem"   # or private_key = "-----BEGIN RSA PRIVATE KEY-----…"
webhook_secret = "…"
# api_url = "https://api.github.com"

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
| `POST /v1/github/webhook` | GitHub (signed with the App's secret) | Installations; pull requests closing (old previews) |
| `POST /v1/projects/{slug}/deployments` | deployers | Announce a deployment |
| `PUT …/deployments/{id}/site`, `…/worker`, `POST …/image` | deployers | What it ships |
| `GET /v1/projects/{slug}/deployments[/{id}]` | deployers | History, one with its log |
| `POST …/deployments/{id}/activate` | deployers | Roll back |
| `DELETE /v1/projects/{slug}/previews/{pr}` | deployers | Remove a pull request's old previews |
| `POST /v1/projects/{slug}/environments` | operators | Add an environment (`{"name": "staging"}`) |
| `DELETE /v1/projects/{slug}/targets/{name}` | operators | Retire a target |
| `GET/POST /v1/projects/{slug}/repos`, `DELETE …/repos/{owner}/{name}` | operators | Linked repos |
| `GET /v1/github/repositories` | operators | What the GitHub App can read, for New project |
| `GET /v1/projects/{slug}/deploy-variables`, `PUT/DELETE …/{env}/{name}` | operators | Variables |
| `GET /v1/deployments`, `GET /v1/repos` | operators | Everything |

## Not built yet

- **Building inside Floor.** CI builds everything.
