# Deploys from GitHub

A repo says what it ships in `floor.toml`, and its GitHub Actions run builds it into **one
`.floor` release file** and ships it. Each push deploys the environment its branch is linked
to: `main` to production, `staging` to a staging environment, and so on. Pull requests don't
deploy (one server can't run a copy per pull request).

Nothing is kept in GitHub: CI signs in with GitHub's OIDC token, and its build gets the
environment's variables and secrets from Floor. Nothing needs Docker or a registry either.

| Kind | What's in the release | How it runs |
|---|---|---|
| `site` | The built files (an SPA, a dashboard) | floord serves them from blob storage, behind a gateway route |
| `app` | A built app: a binary, or a bundle with its runtime | A sandboxed systemd service on the Floor server (`floor-app@`), behind a gateway route |
| `backend` | A backend written with the `floor` framework ([framework.md](framework.md)) | An app, connected to Floor's engine for its triggers and calls |
| `functions` | What `@usefloor/functions` built, with its migrations ([functions.md](functions.md#deploying)) | gVisor sandboxes, started when there's a request or an event and stopped when there isn't |

## floor.toml

```toml
project = "oak"
version = "1.5.0"                          # optional: else the backend crate's version

[[sites]]
name = "dashboard"
build = "bun install --frozen-lockfile && bun run build"
dir = "web/dist"
hostname = "access-control.example.com"   # one of the project's hostnames
spa = true                                 # unknown paths get index.html (browsers only)
# spa_exclude = ["/docs", "/.well-known"]  # paths that 404 instead of getting index.html

# A backend written with the floor framework: the crate next to floor.toml.
[backend]
mount = "access-control.example.com/api"  # under the dashboard's hostname: no CORS
memory_mb = 256
cpu = 1                                    # cores (default 1); apps take it too
# idle = "15m"                             # stop when idle, start on the next request or trigger
# outbound = ["api.github.com"]            # the only hosts it may reach (default: anywhere)
# build = "cargo build --release --locked" # the default
# health = "/api/health"                   # must answer below 500 to go live (default /)

# Or functions, instead of a backend: the ones next to floor.toml (docs/functions.md).
# [functions]
# mount = "access-control.example.com/api"
# memory_mb = 256

# Any other app: its built folder, and how to start it. It listens on $PORT.
[[apps]]
name = "edge"
build = "bun build src/index.ts --compile --outfile dist/edge/edge"
dir = "dist/edge"
run = "./edge"
hostname = "edge.access-control.example.com"
memory_mb = 128
```

- **Addresses:** a hostname (`oak.example.com`), or a hostname and a path for an app or backend
  mounted under it (`oak.example.com/api`). The app sees the whole path (`/api/visits`). A site
  serves a whole hostname.
- **Without a hostname** (`mount = "/api"`, the default; a site or app with no `hostname`), a
  target answers at the project's own address: where it serves already, else the project's
  [address on Floor's domain](#project-addresses), else the only hostname the project has. With
  several, the deploy fails and lists them: name one.
- **SPA fallback:** with `spa = true`, an unknown path gets `index.html` only when the client
  asks for HTML (a browser's `Accept: text/html`); a `fetch`, a script or a device gets a JSON
  404 (`{"error":"not_found"}`), never a 200 of HTML that breaks its parser. Paths an app or
  backend is mounted on under the same hostname (`/api`), and `spa_exclude` (up to 32
  prefixes, whole segments), always 404 from the site.
- **Environments:** floor.toml names production's addresses; staging serves the same targets at
  `staging.<hostname>`, or on Floor's domain at `<project>-staging.<domain>`.
- **Apps on Bun or Node:** compile them to one file (`bun build --compile`) or ship the runtime
  in `dir`. An app runs as its own user with the system read-only, so it can't use what's
  installed on the server.

## Project addresses

With `[deploys] projects_domain` set, every project answers at `<project>.<domain>` from the
moment it's made, and each environment at `<project>-<environment>.<domain>`. Without
this a new customer has nowhere to deploy to until they add a [domain of their
own](gateway.md#customers-own-domains). It's off until it's set.

```toml
[deploys]
projects_domain = "floor-apps.example"

[gateway.acme.dns]                  # one certificate for *.floor-apps.example
provider = "cloudflare"
api_token = "…"
```

To turn it on:

1. **Pick a domain apart from Floor's own.** Projects are other people's pages. On Floor's domain
   one could take a name that passes for Floor, or set cookies Floor's console gets. floord
   refuses to start with `server.public_url`'s or `admin_url`'s hostname, anything under them, or
   a domain above them, and warns about a neighbour (`projects.example.com` beside
   `floor.example.com`). While every project is yours, see
   [sharing Floor's domain](#sharing-floors-domain).
2. **Point `*.<domain>` at the server** and give floord DNS access for the certificate
   ([gateway.md](gateway.md#certificates)). Without `[gateway.acme.dns]` each address gets a
   certificate of its own once the project has devices or users or something is deployed to it,
   and Let's Encrypt limits how many a domain gets in a week.
3. **Before customers use it, get the domain on the
   [Public Suffix List](https://publicsuffix.org/submit/).** Until browsers know it, a page at
   `a.<domain>` can set a cookie for `<domain>` that they then send to every other project there:
   enough to put someone in another session, or to make their requests too large to answer.
   Browsers can take months to pick the list up, so apps should also name their session cookies
   `__Host-…`, which no other hostname can set.

### Sharing Floor's domain

While every project on this Floor belongs to people you trust, `trusted_projects = true` lets
projects use the domain Floor itself is under (`gate.example.com` beside a Floor at
`app.example.com`), or Floor's own hostname (`gate.app.example.com`).

```toml
[deploys]
projects_domain = "example.com"      # or "app.example.com", server.public_url's hostname
trusted_projects = true
```

- **DNS:** point `*.example.com` (or `*.app.example.com`) at the server. Names with a record of their own (`www`, the
  website) keep it. DNS access for floord can wait: without `[gateway.acme.dns]` each address gets
  its own certificate, and Let's Encrypt gives a domain 50 new ones a week.
- **What stays Floor's:** the addresses it answers at (no project gets `app.example.com`, nor the
  one stored files are at, `files.app.example.com`), `admin_url`'s hostname and anything under it,
  the names that pass for Floor's, and its sign-in cookie, which no other hostname can set.
- **Passkeys:** floord refuses to start when `[sign_in] passkey_rp_id` is a domain above Floor's
  hostname that projects share. Under Floor's own hostname a project's page can ask the browser
  for people's Floor passkeys, but Floor refuses the answer: it takes one only from its own pages.
- **What doesn't:** a project's page can still set cookies for `example.com`, and browsers treat
  its requests to Floor as coming from the same site. So before strangers sign up, give projects a
  domain of their own and take `trusted_projects` out. Hostnames that projects already have keep
  working, as long as the DNS record stays.

What to know about addresses:

- **Devices and users' sign-in use them too.** On this address Floor answers a project's devices,
  its users' sign-in and its live updates itself, at
  [a few exact paths](gateway.md#project-addresses). A deploy can't mount an app at one of them,
  and an app that covers one (mounted at `/`, say) is told in the deploy's events what it won't
  get.
- **Projects from before it was set** have no address yet. They get it with their first deploy
  that names no hostname, or when it's added in Settings › General.
- **Customers may drop their project's address and take it back,** but no other name on the
  domain. Names that pass for Floor's (`login`, `billing`, `support`) and `xn--` ones, which show
  in other letters, are refused when a customer makes a project.
- **A deleted project's name stays with its team,** so nobody else gets its address.
- **Changing the domain** moves nothing: projects keep the hostnames they have, so keep the old
  one's DNS and certificate until nothing serves there.

## The release file

`floor build` writes it (`oak-1.5.0+3f2c1ab.floor`), and `floor deploy` builds and ships it, or
ships one given to it:

```
oak-1.5.0+3f2c1ab.floor          a tar
├── floor.json                   the manifest: project, release, commit, branch, each target,
│                                and each part's size and SHA-256
├── sites/dashboard.tar.gz
├── apps/api.tar.gz              the backend's binary
└── apps/edge.tar.gz
```

Floor checks every part against the manifest before anything deploys, keeps the last 5 files per
project (`GET /v1/projects/{slug}/bundles`, each downloadable), and deploys each target as a
deployment of its own. The workflow keeps the file as a run artifact for 14 days too.

```bash
floor build                                   # the .floor file, here
floor deploy                                  # build and ship to production
floor deploy --env staging                    # to the staging environment (oak-staging)
floor deploy oak-1.5.0+3f2c1ab.floor          # ship a file as it is
floor build-env                               # Floor's variables for a build step of your own
```

## Setting a repo up

1. Add the production hostnames to the project: its Settings › General, or `floor domains add`
   ([how a customer proves one](gateway.md#customers-own-domains)). A deploy that names one the
   project doesn't have stops, and says which DNS record is missing or how to add it. One with an [address on Floor's domain](#project-addresses) can deploy
   without any.
2. Link the repo to the project, with the branch that deploys production:
   ```bash
   floor deployments link oak acme/access-control --branch main
   ```
3. **Other environments** (optional): add one, then link its branch. In the console it's one step
   (Settings › Environments); from the CLI:
   ```bash
   floor projects add-env oak staging                                  # makes oak-staging
   floor deployments link oak-staging acme/access-control --branch staging
   ```
4. **Variables and secrets** for the build and the apps go in Floor (Settings › Variables and
   secrets, or `floor deployments set-var`), per environment. Build commands get them as
   environment variables, so `VITE_API_URL` reaches a Vite build.
5. Call Floor's reusable workflow
   ([.github/workflows/floor-deploy.yml](../.github/workflows/floor-deploy.yml)) from the repo, on a
   push to any linked branch:
   ```yaml
   on:
     push: { branches: [main, staging] }
     workflow_dispatch:
   jobs:
     floor:
       uses: alihussnainrb/floor/.github/workflows/floor-deploy.yml@main
       with:
         floor-url: https://app.usefloor.dev
         bun: true
   ```
6. **The floor CLI:** the workflow installs it from Floor itself (`floor-url`'s `/install.sh`,
   no token needed), the newest one unless `floor-version: 0.2.0` pins one. To build it from
   source instead (minutes slower), set `floor-cli: https://github.com/alihussnainrb/floor` and pass
   a token that can read that private repo as the `floor-token` secret.

From a laptop, the same commands deploy with your own sign-in. Install `floor` with
`curl -fsSL https://usefloor.dev/install.sh | sh` (Windows: `irm https://usefloor.dev/install.ps1 | iex`),
and run it again to upgrade; see the [README](../README.md#install-the-floor-cli).

## How a deploy goes

1. **CI builds the release:** floor.toml's build commands run with the environment's variables
   from Floor (secrets masked in the log); a backend is built with cargo.
2. **It ships the file** (`POST /v1/projects/{slug}/bundles`). Floor checks it, keeps it, and
   announces a deployment per target.
3. **Floor makes each one live:**
   - **Sites:** the files go to blob storage under `deploys/<id>/`, and the hostname switches to
     them at once.
   - **Functions:** Floor checks their manifest, runs their migrations and starts an instance to
     see that it does. Then the address and the project's events move to them
     ([functions.md](functions.md#deploying)).
   - **Apps and backends:** the app's files are unpacked for this deployment and it starts as
     `floor-app@<deployment>.service` (the first 27 characters of the deployment's id, without
     dashes) next to the old one. Once it answers its health path, the
     route switches to it and the old one stops, so a deploy drops no requests. One that doesn't
     answer within 90 s fails, and the deployment's log shows its last lines. An app is at
     most 4 GB and 200,000 files unpacked; a site 1 GB.
4. **The deployment's log** (`GET …/{id}`) records each step. `floor deploy` prints it as it goes.

Apps get their environment's variables as environment variables, plus:
- `PORT`, the port it must listen on, on 127.0.0.1 or every address: its own for as long as it
  serves, from 20000 to 29999. It may listen on no other port of that range;
- `FLOOR_URL` (Floor's API), `FLOOR_PROJECT` (e.g. `oak-staging`), `FLOOR_ENVIRONMENT`
  (`production`, `staging`) and `FLOOR_DEPLOYMENT`;
- `DATABASE_URL`, when the project has a database (unless a variable sets it);
- `FLOOR_CACHE_URL` (and `REDIS_URL`, unless a variable sets it) and `FLOOR_CACHE_PREFIX`, when
  the project has a cache: its own Valkey user, limited to keys under the prefix;
- `FLOOR_LINK` and `FLOOR_LINK_TOKEN`: the engine's link, for framework backends
  ([engine.md](engine.md));
- for a framework backend, its migrations ran just before, as a step of the deploy: floord runs
  `<backend> --migrate` once in the release's sandbox (`floor-migrate@<deployment>.service`,
  `deploy/server/systemd/floor-migrate@.service`) and the deployment's log shows each one. One
  that fails stops the deploy; the old version keeps serving. (A server whose install.sh
  predates that unit, and releases from before it, migrate as the backend starts:
  `FLOOR_MIGRATE=1`.)

<a id="who-may-do-what"></a>
**Who may do what.** Going live, a release that says who may do what is held against the one it
replaces, and its log and page (`permissions` in `GET …/deployments/{id}`) show the difference:

```
Permissions: guard loses gates:open, 8 people
Permissions: organization role technician gets gates:open, 196 people
The code names the role "gaurd", which the project doesn't have. Did you mean "guard"?
```

Functions say it in their manifest. For a Rust backend `floor build` asks the binary it built
(`--describe`) and writes `.floor/permissions.json`; when it can't run it, for another machine say,
it tells you, and the deploy shows nothing. A deploy to an environment such as staging also shows
what the release would change in production. None of this stops a deploy. It is also how
organization roles get their permissions from code ([auth.md](auth.md#organizations)).

**The sandbox** (`deploy/server/systemd/floor-app@.service`): a throwaway user of its own
(`app-<deployment>`), so an app can't read another's variables, files or memory, or stop it; the
system read-only, the app's files read-only at `/app`, a private `/tmp` in memory (counted in
`memory_mb`, so an app can't fill the disk; systemd 256+), no devices or new privileges, memory
(`memory_mb`) and CPU caps, and at most 10,000 log lines per 30 s. A firewall
(`deploy/server/config/floor-apps.nft`, loaded by `floor-apps-firewall.service`) lets an app
open connections on the machine only to Postgres, Valkey and DNS: not to floord's internal port,
the MQTT broker, MediaMTX, Garage or another app. It also refuses port 25 and the cloud's
metadata service (link-local addresses). An app's own port answers on loopback only, so also one
that listens on every address is reached through the gateway and no other way. floord may start and stop only `floor-app@`
units (a polkit rule), so it runs apps without being root. On a laptop without systemd, apps run
as plain child processes.

**Whose port it is:** apps share the machine's loopback, so before the gateway uses a new
connection to an app's port, floord checks that the program listening there runs as that app's
user. So while an app sleeps, restarts or has crashed, no other app gets its requests: they wait
for it to wake, or are answered 502 until it's back. On Debian 13 systemd also keeps an app from listening on another's
port (`SocketBindDeny=`). Ubuntu 24.04's systemd is built without that, so there floord stops an
app it finds on another's port, and that app's deployment log says so.

## Environments

- **What one is:** a project of its own under the main one: `sl-staging` for `sl`'s staging. So
  it has its own database, key-value, files, queues, device topics (`sl-staging/…`), camera
  paths, secrets, people and sign-in apps, and nothing in it touches production.
- **Its branch:** each environment is linked to one branch of the repository, and a push to that
  branch deploys it. A branch deploys one environment only.
- **Its addresses:** made with the environment, each of the project's addresses as
  `<environment>.<address>` (`staging.dashboard.street-lights.example.com`), and
  `sl-staging.<domain>` on Floor's domain when it has one for
  [project addresses](#project-addresses). floor.toml names production's addresses; in an
  environment each target is served at its own instead. A hostname under a domain the
  project proved needs no proof of its own. Point its DNS at the server, and the gateway gets the
  certificate.
- **What it costs:** an environment runs only what it deploys: its apps. Delete one you don't need (delete its database and cache first).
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
- **Settings › Variables and secrets:** the values its deploys get, per environment (applied on
  the next deploy), and the values its apps read while they run. In both, each value is a secret
  (encrypted, never shown again) or a plain variable; the dialog's Secure switch picks which.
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

**Setting it up (once):** in your GitHub organization's settings, make a GitHub App:

1. **Webhook:** URL `https://app.usefloor.dev/v1/github/webhook`, with a random secret.
2. **Permissions:**
   - Checks: write;
   - Deployments: write;
   - Contents: read (to see which repos have a `floor.toml`);
   - Metadata: read.
3. **Events:** GitHub sends Installation and Installation repositories to every App, so none
   need ticking (Pull request, while old previews remain).
4. **Key:** generate a private key (Credentials › Key pairs) and give floord the App id, the
   key and the secret. On a server they go in `/etc/floor/floord.env`, which only root reads:
   `FLOORD_DEPLOYS__GITHUB_APP__APP_ID`, `…__PRIVATE_KEY_FILE` (a file root owns, group
   `floor`, mode 0640) and `…__WEBHOOK_SECRET`.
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
floor deployments set-var sl API_URL https://api.street-lights.example.com --env production
floor deployments set-var sl DB_PASSWORD --env production --secret   # asks for it, or reads stdin
floor deployments vars sl
```

- **Per environment:** each environment is a project of its own, so it has its own variables:
  `floor deployments set-var sl-staging API_URL https://staging-api…`. (`production`,
  `preview` and `all` remain for the old previews; set `all` or `production`.)
- **Storage:** values are sealed under the master key. Secret ones are never shown again.
- **When they apply:** on an app's next deploy.
- **Names:** `PORT` and names that start with `FLOOR_` are Floor's own, except a
  project's own settings: `FLOOR_CLIENT_ID` and `FLOOR_CLIENT_SECRET`, the service client an app
  calls Floor's API with ([data.md](data.md)), and the framework's `FLOOR_LOG`,
  `FLOOR_LOG_FORMAT` and `FLOOR_DB_POOL` ([framework.md](framework.md)).

## Configuration

```toml
[deploys]
scheme = "https"
apps = true                                # run apps (systemd, or child processes on a laptop)
# apps_dir = "apps"                        # each release's app files, under floord's folder
# releases_dir = "releases"                # the .floor files kept per project
# projects_domain = "floor-apps.example"   # every project answers at <project>.<domain>
github_audience = "https://app.usefloor.dev"   # default server.public_url
# team_apps = 3                            # what one customer team's apps may take together
# team_memory_mb = 1024
# team_cpu = 2.0

[deploys.github_app]
app_id = 123456
private_key_file = "/etc/floor/github-app.pem"   # or private_key = "-----BEGIN RSA PRIVATE KEY-----…"
webhook_secret = "…"
# api_url = "https://api.github.com"
```

On a server, apps need `floor-app@.service` and its polkit rule, which install.sh puts in place.
Without them floord leaves apps off (it never runs them unsandboxed on Linux).
The rule needs polkitd (install.sh installs it; minimal images and WSL may not have it).

To test the real sandbox on a laptop (WSL or Linux with systemd), `sudo bash
deploy/dev/sandbox-setup.sh` once: it makes the floor user, installs `floor-app@` and
`floor-migrate@` with their polkit rule, and a `floord-test.service` that runs floord as floor
from `/opt/floor-test`, which you may restart without sudo. `sudo bash
deploy/dev/sandbox-teardown.sh` removes all of it. Tested this way: migrations in
`floor-migrate@`, apps as a DynamicUser with CPUQuota, MemoryMax and the outbound allow list,
the engine over `/run/floor/link.sock`, swap, rollback, a failing migration keeping the old
version, and an idle unit started again by a request (0.7 s).

## API

| Route | Who | What |
|---|---|---|
| `POST /v1/deploy-tokens/github` | anyone with a GitHub OIDC token | Trade it for a deploy token |
| `POST /v1/github/webhook` | GitHub (signed with the App's secret) | Installations; pull requests closing (old previews) |
| `GET /v1/projects/{slug}/build-env` | deploy runs, operators | The variables a build gets, secrets marked |
| `POST /v1/projects/{slug}/bundles` | deployers | Ship a `.floor` file: every target in it deploys |
| `GET /v1/projects/{slug}/bundles[/{release}]` | deployers | The kept `.floor` files; one to download |
| `POST /v1/projects/{slug}/deployments` | deployers | Announce one deployment (without a `.floor` file) |
| `PUT …/deployments/{id}/site` | deployers | What it ships |
| `GET /v1/projects/{slug}/deployments[/{id}]` | deployers | History, one with its log |
| `POST …/deployments/{id}/activate` | deployers | Roll back |
| `DELETE /v1/projects/{slug}/previews/{pr}` | deployers | Remove a pull request's old previews |
| `POST /v1/projects/{slug}/environments` | operators | Add an environment (`{"name": "staging"}`) |
| `DELETE /v1/projects/{slug}/targets/{name}` | operators | Retire a target |
| `GET/POST /v1/projects/{slug}/repos`, `DELETE …/repos/{owner}/{name}` | operators | Linked repos |
| `GET /v1/github/repositories` | operators | What the GitHub App can read, for New project |
| `GET /v1/github/repositories/{owner}/{name}/branches` | operators | A repository's branches, and which have a `floor.toml` |
| `GET /v1/github/repositories/{owner}/{name}/floor-toml?branch=main` | operators | That branch's `floor.toml` and what it deploys |
| `GET /v1/projects/{slug}/deploy-variables`, `PUT/DELETE …/{env}/{name}` | operators | Variables |
| `GET /v1/admin/deployments`, `GET /v1/admin/repos` | operators | Everything |
| `GET/PUT /v1/admin/orgs/{team}/app-limits` | operators | A team's limits and what its apps use |

## Limits, idle apps and outbound

- **`memory_mb` and `cpu`:** systemd's `MemoryMax` and `CPUQuota` on the app's unit.
- **Team limits:** a customer team's apps together may run at most 3 at once, with 1024 MB of
  memory and 2 cores between them (floord's `[deploys] team_apps`, `team_memory_mb` and
  `team_cpu`). Every app serving one of the team's projects or environments counts, idle ones
  too; a new release of an app counts instead of the one it replaces. A deploy past them is
  refused (403) and says which limit. Super admins set a team's own limits with
  `PUT /v1/admin/orgs/{team}/app-limits` (`{"apps": 10, "memory_mb": 4096, "cpu": 4}`; `null` goes
  back to the default) and see them, with what the team uses, at `GET` on the same path. Apps
  already running past new limits keep running. Floor's own team (`floor`) has no limits.
  Functions don't count when they're deployed, only while they run: a team's instances share its
  memory limit, and one that has nothing to do makes room.
- **`idle = "15m"`:** floord stops the app after that long with no request through the
  gateway and no trigger from the engine, and starts it again on the next one: the request
  waits for its health path (the engine keeps triggers until it's back). Ticks don't count, and
  a sleeping backend's ticks are skipped. For staging environments and quiet tools.
- **`outbound`:** the app may reach only these hosts, addresses or CIDRs, plus localhost and
  the name servers (`IPAddressDeny=any` with an allow list). Without systemd (a laptop with
  `[deploys] unsandboxed_apps`) nothing is limited, and the deployment's log says so.
- **`[deploys] unsandboxed_apps = true`** runs apps as child processes of floord even where
  systemd is, for development and CI; never on a server.

## Not built yet

- **Building inside Floor.** CI builds everything.
- **Outbound limits by name:** systemd filters addresses, so `outbound` hosts are resolved when
  the app starts; a host that moves is reached again after the app restarts. Ports aren't
  limited.
