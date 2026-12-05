---
title: "Self-host Floor"
description: "Run floord and Postgres on your own Linux server: build it, install it with one script, sign in, and upgrade."
---

By the end of this page Floor runs on your own server at your own hostname, the same Floor as the hosted one: the API and console, the MQTT broker, telemetry, rules, metrics, logs, alerts and the gateway with its TLS certificates. You need a Linux server you can reach over SSH, a hostname you can point at it, and a machine with Rust and Bun to build on.

Floor runs **without Docker**. floord, Postgres, Valkey and MediaMTX are systemd services; the few container images left (WhatsApp, routes, product apps) run on Podman, which has no daemon. With nothing connected the whole server uses a few hundred MB of memory.

## 1. A server

- **Debian 13 (trixie) or Ubuntu 24.04 (noble)**, amd64, freshly installed.
- A hostname pointing at it, such as `floor.example.com`, and a wildcard record (`*.floor.example.com`) for the projects' own addresses and their files.
- These ports open, and nothing else (everything else listens on 127.0.0.1):

| Port | For |
|---|---|
| 22/tcp | SSH |
| 80, 443/tcp | the gateway: sites, the API, the console, video |
| 8883/tcp | MQTTS, for devices |
| 8890/udp | SRT, for cameras |
| 8189/udp | WebRTC, for people watching cameras |

## 2. Build floord and the console

Floor's source is on [GitHub](https://github.com/alihussnainrb/floor). Build on the same OS as the server (or on the server itself), so floord links against the same system libraries:

```bash
git clone https://github.com/alihussnainrb/floor.git
cd floor
cargo build --release -p floord
(cd console && bun install && bun run build)
```

That gives you `target/release/floord` and the console in `console/dist`.

## 3. Install

Copy the checkout (or just `target/release/floord`, `console/dist` and `deploy/server/`) to the server and run the install script as root:

```bash
sudo FLOOR_HOST=floor.example.com \
  FLOORD_BIN=target/release/floord \
  CONSOLE_DIR=console/dist \
  deploy/server/install.sh
```

It's safe to run again; it never overwrites secrets or data. It:

1. installs Postgres 17 with TimescaleDB, PostGIS and pgvector, Valkey (Redis 7 on Ubuntu), pgBackRest, Podman and ffmpeg, plus MediaMTX checked against a pinned SHA-256;
2. sizes Postgres for the machine's memory, and adds a swap file under 6 GB;
3. writes the secrets once to `/etc/floor/floord.env` (mode 0600): the master key, the admin token and the database passwords;
4. writes `/etc/floor/floord.toml` with your hostname, and runs Garage for the projects' files at `files.<your hostname>`;
5. starts everything, and starts it again at boot. Postgres backs up to pgBackRest on the same machine until you point it elsewhere.

## 4. Email

Sign-in links, invitations and your products' messages need an SMTP relay. Uncomment and fill in the line in `/etc/floor/floord.env` (an empty `FLOORD_…=` line still counts as set, and floord won't start):

```bash
# Resend, for example; Amazon SES, Brevo or Zoho work the same way.
FLOORD_NOTIFY__SMTP_URL=smtps://resend:<API key>@smtp.resend.com:465
```

Set `relay = "Resend"` under `[notify]` in `/etc/floor/floord.toml` (it's what the console shows), then:

```bash
sudo systemctl restart floord
```

In the console, add your sending domain and a sender for all projects under **Messages → Email**. Floor's own domains send straight away, since your relay verifies them; a project's domain sends once its SPF and DKIM records are in DNS.

## 5. Sign in

Open `https://floor.example.com` and sign in with the **admin token**, from `/etc/floor/floord.env`:

```bash
sudo grep ADMIN_TOKEN /etc/floor/floord.env
```

Then add yourself as a super admin under **Accounts → People**, sign in as yourself (a passkey, a link by email, GitHub, or a password), and turn the admin token off under **Settings**.

## 6. Upgrade

Pull, build again, and run the install script with `FLOOR_UPGRADE=1`. It replaces floord and the console only, restarts floord and checks it; if the new floord doesn't come up, the previous one goes back. Migrations run when floord starts.

```bash
git pull
cargo build --release -p floord
(cd console && bun run build)
sudo FLOOR_UPGRADE=1 FLOORD_BIN=target/release/floord CONSOLE_DIR=console/dist deploy/server/install.sh
```

To upgrade from GitHub on every push instead, the repository's `deploy` workflow builds a release and sends it over SSH to a deploy user that can only run `floor-deploy`; see `docs/server.md` in the repository.

## What's next

- Point the CLI at your Floor: `floor login --endpoint https://floor.example.com` (see [the CLI](/docs/reference/cli)).
- Make a project and [deploy a backend](/docs/ship/deploy) to it.
- [Connect devices](/docs/services/devices-and-mqtt) over MQTT at `mqtts://floor.example.com:8883`.
