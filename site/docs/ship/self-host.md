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
curl -fsSL https://usefloor.dev/install.sh | sh -s -- --server
```

That's Floor's one installer. It puts the `floor` command-line tool in `~/.local/bin` (the same tool you use from your own machine) and then runs `floor server install`, which sets up the server. On a machine that has `floor` already, run `floor server install` yourself. It asks for sudo when it needs it.

It asks for what Floor needs, so every part you turn on works:

| Question | What for | Skipped |
|---|---|---|
| Hostname | Floor's address, such as `floor.example.com` | needed |
| The first **super user**: email, name, password (10+ characters) | signing in to the console and the admin panel straight away | make a link on the server (step 4) |
| Email: an SMTP URL and a From address | sign-in links, invitations, password resets, alerts | email is off |
| Passkeys | signing in with a device's PIN, fingerprint or face | off |
| GitHub: an OAuth app's client ID and secret | "Continue with GitHub" | off |
| AI: Anthropic or any OpenAI-compatible API, its key, address and model | the console's assistant and projects' models | the assistant is off |

What you skip stays off, and the sign-in page shows only what works: with nothing optional set up, that's email and password.

### Answer up front

For a provisioning script, or to keep the answers, put them in a file and pass it; nothing is asked:

```toml
# floor-server.toml
host = "floor.example.com"

[admin]
email = "you@example.com"
name = "Your Name"
# password: set FLOOR_ADMIN_PASSWORD instead of writing it here

[email]                  # optional
from = "floor@example.com"
from_name = "Floor"
# smtp_url: set FLOOR_SMTP_URL, e.g. smtps://resend:<API key>@smtp.resend.com:465

[sign_in]
passkeys = true

[sign_in.github]         # optional; callback https://floor.example.com/v1/auth/github/callback
client_id = "Ov23…"
# client_secret: set FLOOR_GITHUB_CLIENT_SECRET

[ai]                     # optional
provider = "anthropic"   # or "openai", for any OpenAI-compatible API
model = "claude-opus-5-5"
# base_url = "https://api.anthropic.com"
# api_key: set FLOOR_AI_API_KEY
```

```bash
FLOOR_ADMIN_PASSWORD='a long password' floor server install --config floor-server.toml
```

Secrets can sit in the file too (`password`, `smtp_url`, `client_secret`, `api_key`), but the environment keeps them out of it. `--host`, `--admin-email` and `--admin-name` work on the command line as well, and `--yes` asks nothing and leaves out what isn't given.

### What it does

It downloads Floor's newest release from [GitHub](https://github.com/alihussnainrb/floor/releases) (floord, the console and the install files, built by the repository's `floord-release` workflow), checks it against the release's `SHA256SUMS`, unpacks it in `/var/lib/floor-releases` and runs the install script in it. That script is safe to run again; it never overwrites secrets or data. It:

1. installs Postgres 17 with TimescaleDB, PostGIS and pgvector, Valkey (Redis 7 on Ubuntu), pgBackRest, Podman and ffmpeg, plus MediaMTX checked against a pinned SHA-256, which runs only while a project has a camera;
2. sizes Postgres for the machine's memory, and adds a swap file under 6 GB;
3. writes the secrets once to `/etc/floor/floord.env` (mode 0600): the master key, the admin token and the database passwords;
4. writes `/etc/floor/floord.toml` with your hostname, and runs Garage for the projects' files at `files.<your hostname>`;
5. sets up the sandbox for [functions](/docs/build/functions): gVisor and Bun, about 120 MB of downloads. If this part fails, the install goes on and Floor runs without functions;
6. starts everything, and starts it again at boot. Postgres is backed up on the same disk until you [move the backups to S3](#5-keep-backups-off-the-server).

Then `floor server install` writes your answers: secrets (the SMTP URL, GitHub's secret, the AI key) to `floord.env`, the rest to `floord.toml`. It restarts floord, adds your From address as Floor's sender, and prints what's on and the DNS records still to add.

`--version 0.2.0` installs that version instead of the newest. `--dry-run` asks, downloads, checks and unpacks the release, then prints what it would run and stops. `FLOOR_FILES_HOST` (moves the files' hostname) and `PUBLIC_IP` (the address WebRTC viewers reach) go to the install script from the environment.

## 3. Add a part later

Run `floor server install` again with what you skipped, in a file or on the command line; it changes only what you give:

```bash
FLOOR_SMTP_URL='smtps://resend:<API key>@smtp.resend.com:465' floor server install --config email.toml
```

Or edit the files by hand and run `sudo systemctl restart floord`:

- **Email**: `FLOORD_NOTIFY__SMTP_URL=…` in `floord.env`, and `relay = "Resend"` under `[notify]` (what the console shows). Add your sending domain and a sender for all projects under **Messages → Email**. Floor's own domain sends straight away, since your relay checks it; a project's domain sends once its SPF and DKIM records are in DNS.
- **Passkeys**: `passkeys = true` under `[sign_in]`.
- **GitHub**: `client_id` under `[sign_in.github]`, and `FLOORD_SIGN_IN__GITHUB__CLIENT_SECRET=…` in `floord.env`.
- **AI**: `FLOORD_AI__ANTHROPIC_API_KEY=…` or `FLOORD_AI__OPENAI_API_KEY=…` in `floord.env`. Under `[ai]`, the model's name picks the API: `claude-…` (the default is `claude-opus-5-5`) or `anthropic/<model>` uses the Anthropic API, `openai/<model>` the OpenAI-compatible one. Set `anthropic_base_url` or `openai_base_url` when it isn't the provider's own address. The assistant's replies may use `assistant_max_tokens` tokens each (16,000 unless set), reasoning included: raise it for a model that always reasons, such as SubQ Savant (64000). Projects' own AI calls use the same settings; see [AI](/docs/services/ai).

## 4. Sign in

The email and password you gave make two accounts:

- **Your projects**: open `https://floor.example.com` and sign in. You own Floor's own team, `floor`. Add a passkey or link GitHub under your account if those are on.
- **The admin panel**, for the server, teams, people and backups: open `https://floor.example.com/admin/login`. This is a super user account, so the first sign-in sets up an authenticator app, and later ones ask for its code. Once you're in, turn the admin token off under **Settings**.

If you skipped the super user, or can't sign in any more, make a link on the server. It works once, for 24 hours:

```bash
sudo floor-superuser you@example.com --name "Your Name"
```

Leave out `--name` for a super user you have already, and add `--forget-authenticator` if you lost the phone. Then add people for the projects in the admin panel under **People**, each with a team and a role.

## 5. Keep backups off the server

Floor backs up Postgres, every project's database included: each change within a minute, and a full or differential backup every night, encrypted. A new server keeps them on its own disk, so losing the disk would lose the data and the backups together. Move them to an S3 bucket:

1. In AWS, make a private bucket in a region near the server, and an access key that may do only this (`s3:ListBucket` on the bucket; `s3:GetObject`, `s3:PutObject` and `s3:DeleteObject` on what's in it). `deploy/aws/backups-bucket.sh` in [Floor's repository](https://github.com/alihussnainrb/floor) makes both, from AWS CloudShell: `bash backups-bucket.sh my-floor-backups eu-central-1`. The recovery password it also prints is only for a server that GitHub Actions deploys.
2. On the server, give Floor the bucket. It asks for the key, tries the bucket before it changes anything, and takes the first full backup. From then on Floor also copies the projects' files there, once an hour; `--no-files` leaves them out:

   ```bash
   sudo floor-backups s3 --bucket my-floor-backups --region eu-central-1
   ```

3. Save what a restore needs in a password manager. Without the passphrase nobody can read the backups, you included:

   ```bash
   sudo floor-backups recovery
   ```

4. Prove that they restore. This restores a copy beside the live server, checks it and removes it; do it again every few months:

   ```bash
   sudo floor-backups drill
   ```

Another S3-compatible store works too: add `--endpoint s3.example.com`. `floor-backups status` says where backups are, and the admin panel shows it under **Backups**, with the last drill. Floor alerts you when changes or files stop arriving there.

**If you lose the server**, install Floor on a new one with the same hostname and run this with what you saved; it can also stop at a moment you choose, with `--time "2026-11-12 09:30:00+05"`:

```bash
sudo floor-backups restore --bucket my-floor-backups --region eu-central-1
```

It puts back the databases, then the projects' files, sites included. If the files stop halfway, `sudo floor-backups restore-files` goes on. Files are at most about an hour older than what you lost. Their contents are encrypted in the bucket; their names aren't.

The backups don't hold your other settings in `/etc/floor` or your apps' and functions' builds, so copy the settings yourself, and deploy again after a restore.

`floor-backups` comes with the next Floor release after 25 December 2026. `floor server upgrade` puts it on a server you already have. The projects' files need a release after 29 December 2026; when backups are in S3 already, run `sudo floor-backups s3` once more after that upgrade to start copying them.

## 6. Upgrade

```bash
floor server upgrade
```

It asks nothing. It replaces floord and the console, restarts floord and checks it; if the new floord doesn't come up, the previous one goes back. If the release's install files changed since your last install, the whole install runs again instead. Migrations run when floord starts. `floor server status` shows the services, the address and floord's version.

To upgrade the `floor` tool itself, run the installer again (without `--server`).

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
