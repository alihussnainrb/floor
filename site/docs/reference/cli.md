---
title: "The floor CLI"
description: "Installing the floor command, signing in, and every command it has, grouped by what it's for."
---

`floor` is the command-line tool for Floor: it makes and runs backends, builds and ships
releases, and manages a project's data, devices and messages. `floor <command> --help` lists a
command's arguments.

## Install

On Linux and macOS:

```bash
curl -fsSL https://usefloor.dev/install.sh | sh
```

On Windows, `irm https://usefloor.dev/install.ps1 | iex`. Or build it from crates.io:

```bash
cargo install usefloor --features cli
```

## Sign in

```bash
floor login
```

`floor login` signs in and saves the endpoint and token in `<config dir>/floor/credentials.toml`
(`~/.config/floor` on Linux, `%APPDATA%\floor` on Windows). Later commands use what it saved.

- **In a terminal** (or with no token piped in), it shows a code like `BKQT-MWZR` and opens the
  console's `/cli` page in your browser, with the code filled in. Sign in there if you aren't,
  check the code matches your terminal, and approve; the CLI gets an access token of yours that
  lasts 90 days. This works however you sign in to the console: an email link, a passkey or a
  password. Approve only a code your own terminal shows. With no browser to open, the CLI prints
  the link; open it on any machine.
- **On a machine without a browser** (CI, a server), make an access token in the console and
  pipe it in: `floor login --with-token < token.txt`. A token piped in without the flag is
  read too.
- **With `--email`** it asks for a password, for accounts that have one.

`floor login` always signs in to `https://app.usefloor.dev`, whatever an earlier login saved; use
`--endpoint <url>` to sign in to a Floor of your own.

The saved token goes only to the endpoint it came from: a command with `--endpoint` pointing
elsewhere doesn't send it.

### Global flags

| Flag | Environment variable | |
|---|---|---|
| `--endpoint <url>` | `FLOOR_ENDPOINT` | Floor's URL. Default: the one `floor login` saved, else `https://app.usefloor.dev`. |
| `--token <token>` | `FLOOR_TOKEN` | A session or access token. Default: the one `floor login` saved. |
| `--json` | | Print JSON instead of tables. |

### Account

| Command | |
|---|---|
| `floor login [--with-token \| --email <email>]` | Sign in (in the browser by default) and save the endpoint and token for later commands. |
| `floor whoami` | Who the saved token belongs to. |
| `floor status` | Floor's health. |
| `floor tokens list [--mine]` | Personal access tokens. |
| `floor tokens create <name> [--scope read\|write] [--area <area>[:read\|write]]… [--project <slug>]… [--days <n>]` | Make a token for scripts, CI and AI tools. The secret is shown once. Areas: `packages`, `deploys`, `data`, `devices`, `messages`, `watch`, `platform`. |
| `floor tokens revoke` | Stop a token now. |
| `floor mcp config [--tool claude\|codex\|cursor\|other]` | Print how to connect an AI tool to Floor's MCP server. |

## Developing

| Command | |
|---|---|
| `floor new <name> [--project <slug>]` | Make a backend on the framework in `./<name>`: `Cargo.toml`, `floor.toml`, `build.rs`, `src/`, `api/health.rs`, `permissions.rs`, `channels.rs`, a first migration and a test. |
| `floor new <name> --ts` | Make [functions](/docs/build/functions) in TypeScript instead: `package.json`, `floor.toml`, `api/health.ts`, `permissions.ts`, `channels.ts`, a first migration and a test. From version 0.7. |
| `floor new <name> --functions` | Make functions in Rust: a backend's files, with `[functions]` in `floor.toml`. From version 0.7. |
| `floor new route <path> [--method get\|post\|put\|patch\|delete] [--public \| --role <roles> \| --can <resource:action>]` | Add a route under `api/`: `floor new route "visits/[id]" --can visits:read`. Without `--public`, `--role` or `--can`, it is `signed_in`. |
| `floor new job <name> (--every <interval> \| --cron <schedule> \| --queue <queue> [--concurrency <n>])` | Add a tick, a cron schedule or a queue's jobs under `jobs/`. |
| `floor new mqtt <name> [--filter <filter>]` | Add an MQTT handler under `on/mqtt/`; the filter defaults to `+/events`. |
| `floor dev [--project <slug>] [--port <port>] [--database-url <url>] [--ts <file>] [--web]` | Run the backend in this folder against Floor. On every save it rebuilds, regenerates the dashboard's client and restarts. |
| `floor dev [--events] [--project <slug>] [--port <port>] [--database-url <url>]` | Run the functions in this folder, with the project's real events. Deployed functions keep their events unless `--events` takes them while it runs. From version 0.7. |
| `floor test [-- <cargo test args>]` | Run the backend's tests (`cargo test`) against the local Postgres. Each `TestApp` makes a database of its own there. |
| `floor prepare [--database-url <url>]` | Check the backend's `query!` SQL against its migrated dev database and keep what builds need in `.sqlx/`. Commit it: deploys and CI then check offline. |

`floor dev` runs against the project in `floor.toml` unless `--project` names another; use a
dev environment (`--project sac-dev`), not production, because Floor sends that project's
triggers to your backend. Its database defaults to `<name>_dev` on the local Postgres
(`FLOOR_DEV_POSTGRES`). `floor new route`, `job` and `mqtt` write TypeScript in a project of
TypeScript functions; functions have no `--every`. `--floor-path <dir>` on `floor new` uses the
framework from a checkout of Floor. `--link <address>` says where a backend connects to Floor when
the endpoint you signed in to doesn't tell. `--web` also runs the dashboard's dev server in `web/`. See
[The dev loop](/docs/build/dev-loop).

`floor test` sets `FLOOR_TEST_DATABASE_URL` from `--postgres`, `FLOOR_DEV_POSTGRES`, or the
local default. See [Testing](/docs/reference/testing).

## Shipping

| Command | |
|---|---|
| `floor build [<target>…] [--env <name>] [--out <dir>] [--skip-build] [-c <floor.toml>]` | Build what `floor.toml` describes into one `.floor` release file, without deploying it. |
| `floor deploy [<target>… \| <file>.floor] [--env <name>] [-m <message>]` | Build the `.floor` release and ship it, or ship a `.floor` file as it is. Prints the deployment's log as it goes. |
| `floor build-env [--env <name>]` | The environment's build variables, for a build step of your own: added to `$GITHUB_ENV` in GitHub Actions (secrets masked), else printed as `export` lines. |
| `floor deployments list [<project>] [--target <name>]` | Recent deployments. |
| `floor deployments show <project> <id>` | One deployment and its log. |
| `floor deployments rollback <project> <id>` | Serve an earlier ready deployment again. |
| `floor deployments retire <project> <target>` | Stop serving a target everywhere; its history stays. |
| `floor deployments repos [<project>]` | GitHub repositories that deploy to a project. |
| `floor deployments link <project> <owner/repo> [--branch <branch>]` | Let a repository's GitHub Actions deploy to a project from a branch (default `main`). |
| `floor deployments unlink <project> <owner/repo>` | Stop it. |
| `floor deployments vars <project>` | Variables apps get, per environment. |
| `floor deployments set-var <project> <name> [<value>] [--env production\|preview\|all] [--secret]` | Set one. Without the value it is asked for, or read from stdin, which keeps a secret out of shell history. A secret is never shown again. |
| `floor deployments rm-var <project> <name> [--env …]` | Remove one. |

`--env staging` deploys to the project's staging environment, `<project>-staging`. `--config`
(`-c`) names another `floor.toml`, and `--message` (`-m`) is a note shown with the deployment. In
GitHub Actions, `floor deploy` signs in with the run's OIDC token (the job needs `permissions:
id-token: write`), and the branch decides the environment. `--audience` asks GitHub for a token
with another audience than Floor's URL. See [Deploy](/docs/ship/deploy) and
[floor.toml](/docs/reference/floor-toml).

## Projects and access

| Command | |
|---|---|
| `floor projects list` | Every project. |
| `floor projects show <slug>` | One project: its hostnames and prefixes. |
| `floor projects create <slug> [--name <name>] [--host <hostname>]… [--timezone <zone>]` | Make a project. Its slug can't be another project's on the same Floor. Without `--name` it's named after the slug (`street-lights` is "Street Lights"). Its schedules and days are read in its time zone: this computer's unless you name one. |
| `floor projects add-env <slug> <name> [--host <hostname>]…` | Add an environment (`staging`): a project of its own, `<slug>-<name>`, with its own data. |
| `floor projects update <slug> [--name <name>] [--host <hostname>]… [--color <#rrggbb>] [--timezone <zone>]` | Change one. `--host` replaces all its hostnames, and is for whoever runs the Floor. For a domain of your own, use `floor domains add`. |
| `floor projects delete <slug> --yes` | Delete one, with its files, releases, devices and secrets. Its apps stop. Delete its database and cache first. |
| `floor domains list <project>` | The project's domains: how far each is, and the DNS records it still needs. |
| `floor domains add <project> <hostname>` | Add a [domain of your own](/docs/ship/deploy#use-your-own-domain), and show the DNS records that prove it's yours and bring visitors here. |
| `floor domains check <project> <hostname>` | Look at its DNS now, and say what's missing. It exits with 1 until the domain is connected. |
| `floor domains remove <project> <hostname>` | Stop serving the project there. |
| `floor secrets list <project>` | The values a project's apps read: plain ones with their value, secrets without. |
| `floor secrets set <project> <name> [--value <value>] [--plain]` | Set a value, a secret unless `--plain`. Without `--value` it is read from stdin, which keeps it out of shell history. |
| `floor secrets delete <project> <name>` | Delete one. |
| `floor users …` | Floor accounts: `list`, `show`, `create`, `set-password`, `roles <user> --role <project:role>…`, `disable`, `enable`, `link`, `delete`. |
| `floor invite --email <email> --name <name> [--org <slug>] [--role <project:role>]…` | Invite someone: makes their account and prints a link to set a password. |
| `floor orgs list \| create <slug> --name <name> \| delete <slug>` | Organizations: customers, and the team that runs Floor. |
| `floor roles list` | The roles each project defines. |
| `floor roles set <project> <role[=description]>… [--move <old>=<new>]…` | Replace a project's roles. For a role you leave out that people hold, `--move` says which one they get instead (from version 0.7). |
| `floor clients list <project>` | A project's sign-in clients: OIDC apps and service accounts. |
| `floor clients create <project> <client-id> --name <name> --kind …` | Register one. A service client's secret is printed once. |
| `floor clients rotate-secret <project> <client-id>` | Replace a service client's secret; the old one stops at once. |
| `floor clients delete <project> <client-id> --yes` | Delete one. |

**`floor domains` isn't released yet.** Until it is, use the project's Settings › General in the
console. Only an owner of the team can add or remove a domain; everyone in it can list and check.

## Data

| Command | |
|---|---|
| `floor db list \| show <project>` | Project databases, with size and connections. |
| `floor db create <project>` | Create the project's database and its `<project>_app` role. |
| `floor db update <project>` | Install more extensions or change the connection limit. |
| `floor db url <project>` | Print the connection URL, password included: `psql "$(floor db url sac)"`. |
| `floor db migrate <project> --source <dir>` | Apply a directory of sqlx migrations to the project's database. |
| `floor db rotate-password <project>` | Give the role a new password and print the new URL. The project's functions start again with it; other backends get it when they restart. |
| `floor db delete <project> --yes` | Drop the database and its role, for good. |
| `floor cache list \| show \| create \| url \| rotate-password \| delete` | The project's Valkey user, confined to keys and channels under `<project>:`. |
| `floor kv namespaces` | Every project's KV namespace, with counts. |
| `floor kv list <project> [--prefix <p>]` | Keys in a namespace. |
| `floor kv get <project> <key>` | Print a value (raw bytes to stdout). |
| `floor kv put <project> <key> [--value <v> \| --file <path>] [--ttl <seconds>]` | Store a value; from stdin without `--value` or `--file`. |
| `floor kv delete <project> <key>` | Delete a key. |
| `floor blob info` | The store, with usage per project and lifecycle rules. |
| `floor blob ls <project> [--prefix <p>]` | Objects under the project's prefix. |
| `floor blob put <project> <file> [--key <key>] [--content-type <type>]` | Upload a file. |
| `floor blob get <project> <key> [-o <file>]` | Download an object (`-o -` for stdout). |
| `floor blob url <project> <key>` | Print a signed download URL. |
| `floor blob rm <project> <key>` | Delete an object. |
| `floor blob rules <project> [--rule <prefix>=<days>]… [--clear]` | Show or replace lifecycle rules: `--rule snapshots/=30`. |
| `floor jobs queues [<project>]` | Every queue with jobs. |
| `floor jobs enqueue <project> <queue> [--payload <json>] [--delay <seconds>]` | Add a job. |
| `floor jobs list <project> <queue>` | Jobs in a queue, newest first. |
| `floor jobs show \| retry \| delete <project> <id>` | One job; put a failed one back with fresh attempts; delete one. |
| `floor jobs work <project> <queue>` | Take jobs from a queue by hand: claim them, print them, complete them. |
| `floor cron list [<project>]` | Schedules, including the `floor.<name>` entries of `#[cron]` handlers. |
| `floor cron set <project> <name> --schedule <cron> --queue <queue> [--payload <json>] [--timezone <tz>]` | Create or replace a schedule that enqueues a job each time it fires. |
| `floor cron pause \| resume \| run \| delete <project> <name>` | Pause, resume, run now, or delete a schedule. |
| `floor ingest list \| set \| test \| delete` | Rules that turn device messages into rows in a project's database. |
| `floor backups status \| now` | Backups of the Postgres server, whether they are off the server, WAL archiving, the hourly copy of the projects' files and restore drills. On the server itself, `sudo floor-backups` moves them to S3, tries a restore and puts files back: [Self-host Floor](/docs/ship/self-host#5-keep-backups-off-the-server). |

## Realtime and devices

| Command | |
|---|---|
| `floor realtime status` | The MQTT bridge and open realtime connections. |
| `floor realtime watch <project> [--channels <list>]` | Print messages as they arrive. |
| `floor realtime publish <project> <channel> --data <json> [--org <slug>]` | Send JSON to everyone listening on an `app:<name>` channel, or to one organization's. |
| `floor realtime access <project>` | Who may listen: devices, and each channel. |
| `floor realtime declare <project> <channel> [--can <permission>] [--role <role>]… [--org]` | Declare an app channel, for a backend that isn't on the framework (that one declares its own in `channels.rs`). |
| `floor realtime undeclare <project> <channel>` | Take one back. |
| `floor devices list [<project>] [--status <status>]` | Devices: gateways, controllers, edge boxes. `--status` is `pending`, `active` or `revoked`. |
| `floor devices list … [--online \| --offline] [--search <text>] [--org <slug>] [--type <type>] [--firmware <version>] [--limit <n>]` | Only the devices that match all of these, at most `--limit` of them ([Find devices in a large fleet](/docs/services/devices-and-mqtt#find-devices-in-a-large-fleet)). From version 0.7.1. |
| `floor devices show <device>` | One device, by id or `project/HARDWARE-ID`. |
| `floor devices config <device> [--set key=value]… [--remove key]…` | Show the desired and reported config, or change desired settings. |
| `floor devices command <device> <name> [--args <json>] [--timeout <seconds>] [--no-wait]` | Send a command and wait for the device's answer. |
| `floor devices commands` | Recent commands and their answers. |
| `floor devices approve \| revoke \| delete` | Approve a pending device; reject or revoke one; delete one. |
| `floor devices simulate <project> --hardware-id <id> [--allow-shell]` | Act as a device: make a key, claim, wait for approval, get a token, connect to MQTT. With `--allow-shell` it answers Floor Connect too, as you, on this computer. |
| `floor connect <project>/<device>` | Open a shell on a Linux device. Ctrl-] leaves it. |
| `floor connect [--timeout <seconds>] <project>/<device> -- <command>` | Run one command there, print what it prints and end with its exit code (255 when it was stopped). It gets 30 seconds, or up to 300 with `--timeout`. `--json` gives output, errors and exit code apart. |
| `floor connect <project>/<device> --screenshot[=<file>]` | Save a picture of its screen as a JPEG: in this folder with the device's ID and the time as its name, or as `<file>`. `-` writes it to the output. From version 0.7.1. |
| `floor connect <project>/<device> --screen` | Open its live screen in your browser, to look at it or use its mouse and keyboard. From version 0.7.1. |
| `floor claim-codes list \| create \| delete <project>` | Claim codes to print on device labels (shown once). |
| `floor media …` | Cameras, viewer leases, snapshots and recordings: `status`, `cameras`, `add`, `set`, `remove`, `watch`, `leases`, `end`, `snapshot`, `recordings`. |
| `floor releases …` | Signed firmware and edge models, rolled out in rings: `list`, `show`, `upload`, `rollout`, `pause`, `resume`, `abort`, `advance`, `remove`, `keys list \| add \| revoke`. |

See [Devices and MQTT](/docs/services/devices-and-mqtt) and [Floor Connect](/docs/services/floor-connect).

## Messaging

| Command | |
|---|---|
| `floor messages send <project> --to <to> (--template <name> [--var name=value]… \| [--subject <s>] --text <t>) [--sms \| --whatsapp \| --push] [--lang en\|ur]` | Send an email, SMS, WhatsApp message or push notification through the project's providers. |
| `floor messages list [<project>] [--status <status>]` | The message log, newest first. |
| `floor messages show <id>` | One message with its timeline and bodies. |
| `floor messages retry <id>` | Send a failed message again. |
| `floor messages stats [<project>]` | Counts by status over 30 days. |
| `floor templates list \| show \| put \| test \| delete` | Message templates in English and Urdu. `put <project> <name> --file <json>` saves the next version. |
| `floor email …` | Floor's own relay: sending domains (SPF, DKIM, DMARC), sender addresses and the suppression list: `status`, `add-domain`, `check-domain`, `remove-domain`, `add-sender`, `remove-sender`, `suppressions`, `suppress`, `unsuppress`. |
| `floor providers list \| add \| update \| test \| remove <project> …` | The services a project sends through: `add <project> <kind> [--set name=value]… [--secret <name>]… [--secret-file name=path]… [--role main\|backup\|off]`. Secrets are asked for or read from stdin. |
| `floor providers whatsapp show \| check <project> <id>` | A WhatsApp number (a `whatsapp_cloud` provider): `show` prints its state at Meta, the callback URL and the verify token to paste into the Meta app; `check` asks Meta about it now and subscribes the app to its webhooks again. |
| `floor push tokens \| register \| unregister <project>` | Push tokens (Expo, Firebase, Apple) registered by a project's app; `register … --kind expo\|fcm\|apns`. |
| `floor webhooks …` | Signed callbacks: `list`, `add`, `update`, `remove`, `rotate-secret`, `test`, `deliveries`, `delivery`, `redeliver`, `redeliver-failed`, and `receive`, a local endpoint that checks signatures and prints each event. |

See [Messages](/docs/services/messages).

## Gateway

| Command | |
|---|---|
| `floor gateway status` | Listeners, certificate mode and totals. |
| `floor gateway routes [<project>]` | Routes by hostname. |
| `floor gateway add \| update \| remove` | Add, change or remove a route. |
| `floor gateway certs` | TLS certificates of routed hostnames. |
| `floor gateway renew <hostname>` | Request a certificate now. |
| `floor gateway logs [<project>] [--host <hostname>] [--errors] [--follow]` | Recent requests, newest first. |

## Logs

| Command | What it does |
|---|---|
| `floor logs [<project>] [<term>]… [--not <term>]… [--since 1h] [--level <level>]… [--source <app>]… [-n 200] [--follow]` | What the project's apps print and what Floor says about it. Terms are words or `field:value`, and all must match; `--not` leaves out what its term matches. The project defaults to floor.toml's. |

## AI

| Command | |
|---|---|
| `floor ai status` | Providers, the default model and the last day's totals. |
| `floor ai ask <project> <prompt> [--model <m>] [--system <s>] [--max-tokens <n>]` | Ask a model once, as the project. |
| `floor ai usage <project> [--days <n>]` | What a project used and its limits. |
| `floor ai limits <project> [--tokens <n>]` | Set a project's monthly token limit. |

See [AI](/docs/services/ai).

## Your own server

| Command | |
|---|---|
| `floor server install [--config <file>] [--host <hostname>] [--version <v>]` | Set up Floor on this machine, or add a part to it. |
| `floor server upgrade [--version <v>]` | Move it to a newer release; the one before goes back if the new one doesn't come up. |
| `floor server status` | Floor's services, its address and its version. |

See [Self-host Floor](/docs/ship/self-host).
