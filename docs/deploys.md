# Deploys from GitHub

A repo says what it ships in `floor.toml`, and its GitHub Actions run deploys it. A push to the
production branch deploys production; each pull request gets a preview at its own hostname,
removed when the PR closes. CI signs in with GitHub's OIDC token, so repos hold no Floor secret.

Three kinds of target:

| Kind | What Floor runs | How it's served |
|---|---|---|
| `site` | The built files (an SPA, a dashboard), stored in blob storage | floord itself, behind a gateway route for the hostname |
| `app` | A container image CI built and pushed | Docker on the Floor server, behind a gateway route to the container |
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
   floord credentials under `[[deploys.registries]]`.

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
  `<target>-pr-<n>.<project>.<deploys.preview_domain>`, e.g.
  `dashboard-pr-12.sl.preview.inlights.ai`.
- **DNS and certificates:** point a wildcard DNS record per project
  (`*.sl.preview.inlights.ai`) at the server. Wildcard certificates are coming in 9d (DNS-01).
- **What previews get:** the `preview` and `all` variables, never `production` ones.
- **Workers:** a preview runs as its own worker, `<name>-pr-<n>`.
- **When the PR closes:** CI calls `floor deploy --close`. The routes, hostnames, containers and
  preview workers go, and stored files are deleted unless a promoted deployment still uses them.

## Rollback and promote

```bash
floor deployments list sl
floor deployments rollback sl <deployment>     # serve an earlier ready one again
floor deployments promote sl <preview>         # the preview's files, image or component to production
floor deployments retire sl <target>           # stop serving it everywhere; history stays
```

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
apps = true                                # ask Docker to run apps
github_audience = "https://floor.inlights.ai"   # default server.public_url

[[deploys.registries]]
server = "ghcr.io"
username = "inlights-bot"
password = "…"                             # a read-only package token
```

floord reaches Docker through its socket (`/var/run/docker.sock`, or Docker Desktop's pipe). When
floord runs in compose, mount the socket and set `docker_network` so the gateway reaches apps by
container name.

## API

| Route | Who | What |
|---|---|---|
| `POST /v1/deploy-tokens/github` | anyone with a GitHub OIDC token | Trade it for a deploy token |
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

- **9b, the GitHub App:** check runs, deployment statuses and a PR comment with the preview link,
  plus removing previews from the PR-closed webhook, so a repo needs no extra job for that.
- **9c, console screens:** deployments, a deployment with its log, repos and variables. They
  will be designed and approved first.
- **9d, wildcard certificates for preview hostnames:** ACME DNS-01 through Cloudflare's API.
  Today each preview hostname gets its own certificate (HTTP-01).
- **Building inside Floor.** CI builds everything.
- **A released `floor` binary.** The workflow installs the CLI with cargo for now.
