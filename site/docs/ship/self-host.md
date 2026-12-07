---
title: "Self-host Floor"
description: "Run floord and Postgres on your own Linux server: install it with one command, sign in, and upgrade."
---

By the end of this page Floor runs on your own server at your own hostname, the same Floor as the hosted one: the API and console, the MQTT broker, telemetry, rules, metrics, logs, alerts and the gateway with its TLS certificates. You need a Linux server you can reach over SSH and a hostname you can point at it.

Floor runs **without Docker**. floord, Postgres, Valkey, MediaMTX and your apps are systemd services; the one container image left, Garage (the projects' files), runs on Podman, which has no daemon. With nothing connected the whole server uses a few hundred MB of memory.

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

## 2. Install

On the server:

```bash
curl -fsSL https://floor.yarrel.com/install-server.sh | sudo bash
```

This installs the server. The `floor` command-line tool you use from your own machine has its own installer, `/install.sh`; see [the CLI](/docs/reference/cli).

It asks for your hostname and for the first **super admin** (email, name and a password of 10 characters or more), whom it makes once floord is up, so you can sign in to the console straight away. Press Enter at the email to skip that and sign in with the admin token instead (step 4). To answer up front, put them on the command line; it then asks only for the password:

```bash
curl -fsSL https://floor.yarrel.com/install-server.sh | sudo bash -s -- --host floor.example.com --admin-email you@example.com --admin-name "Your Name"
```

With no terminal to ask in (a provisioning script), set `FLOOR_HOST`, `FLOOR_ADMIN_EMAIL` and `FLOOR_ADMIN_PASSWORD` after `sudo` instead.

It then downloads Floor's newest release from [GitHub](https://github.com/alihussnainrb/floor/releases) (floord, the console, these docs and the install files, built by the repository's `floord-release` workflow), checks it against the release's `SHA256SUMS`, unpacks it in `/var/lib/floor-releases` and runs the install script in it. That script is safe to run again; it never overwrites secrets or data. It:

1. installs Postgres 17 with TimescaleDB, PostGIS and pgvector, Valkey (Redis 7 on Ubuntu), pgBackRest, Podman and ffmpeg, plus MediaMTX checked against a pinned SHA-256;
2. sizes Postgres for the machine's memory, and adds a swap file under 6 GB;
3. writes the secrets once to `/etc/floor/floord.env` (mode 0600): the master key, the admin token and the database passwords;
4. writes `/etc/floor/floord.toml` with your hostname, and runs Garage for the projects' files at `files.<your hostname>`;
5. starts everything, and starts it again at boot. Postgres backs up to pgBackRest on the same machine until you point it elsewhere.

Put other settings after `sudo`: `FLOORD_VERSION=0.2.0` installs that version instead of the newest, `FLOOR_FILES_HOST` moves the files' hostname, and `PUBLIC_IP` sets the address WebRTC viewers reach. To look before installing, save the script and run it with `--dry-run`: it downloads and checks the release, then prints what it would run.

## 3. Email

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

## The console's assistant (optional)

The console's assistant needs a model key. It works with Anthropic's API, any OpenAI-compatible API (OpenAI, Groq, OpenRouter, Ollama, vLLM…) and any Anthropic-compatible one. Put the key in `/etc/floor/floord.env`:

```bash
FLOORD_AI__ANTHROPIC_API_KEY=sk-ant-…
# or, for an OpenAI-compatible API:
FLOORD_AI__OPENAI_API_KEY=sk-…
```

Choose the model, and the address if it isn't the provider's own, under `[ai]` in `/etc/floor/floord.toml`. The model's name picks the API: `claude-…` (the default is `claude-opus-5-5`) or `anthropic/<model>` uses the Anthropic API, `openai/<model>` the OpenAI-compatible one.

```toml
[ai]
default_model = "openai/gpt-5"
# openai_base_url = "https://api.openai.com/v1"         # the default
# anthropic_base_url = "https://api.anthropic.com"      # the default
```

Then `sudo systemctl restart floord`. Projects' own AI calls use the same settings; see [AI](/docs/services/ai).

## 4. Sign in

Open `https://floor.example.com` and sign in with the super admin's email and password. Add a passkey or GitHub under your account if you like, and turn the admin token off under **Settings**.

If you skipped the super admin, sign in with the **admin token** from `/etc/floor/floord.env` instead, add yourself under **Accounts → People**, and sign in as yourself:

```bash
sudo grep ADMIN_TOKEN /etc/floor/floord.env
```

## 5. Upgrade

Run the same command with `FLOOR_UPGRADE=1`; it asks nothing. It replaces floord, the console and the docs only, restarts floord and checks it; if the new floord doesn't come up, the previous one goes back. If the release's install files changed since your last install, the whole install runs again instead. Migrations run when floord starts.

```bash
curl -fsSL https://floor.yarrel.com/install-server.sh | sudo FLOOR_UPGRADE=1 bash
```

To upgrade from GitHub on every push instead, the repository's `deploy` workflow builds a release and sends it over SSH to a deploy user that can only run `floor-deploy`; see `docs/server.md` in the repository.

## Build from source instead

For a change of your own, or a machine the releases don't cover. Build on the same OS as the server (or on the server itself), so floord links against the same system libraries; you need Rust and Bun:

```bash
git clone https://github.com/alihussnainrb/floor.git
cd floor
cargo build --release -p floord
(cd console && bun install && bun run build)
```

Copy `target/release/floord`, `console/dist` and `deploy/server/` to the server and run the install script as root, from the checkout's folder:

```bash
sudo FLOOR_HOST=floor.example.com \
  FLOORD_BIN=target/release/floord \
  CONSOLE_DIR=console/dist \
  FLOOR_ADMIN_EMAIL=you@example.com FLOOR_ADMIN_PASSWORD='a long password' \
  deploy/server/install.sh
```

To upgrade, pull, build again, and run it with `FLOOR_UPGRADE=1` in place of `FLOOR_HOST`.

## What's next

- Point the CLI at your Floor: `floor login --endpoint https://floor.example.com` (see [the CLI](/docs/reference/cli)).
- Make a project and [deploy a backend](/docs/ship/deploy) to it.
- [Connect devices](/docs/services/devices-and-mqtt) over MQTT at `mqtts://floor.example.com:8883`.
