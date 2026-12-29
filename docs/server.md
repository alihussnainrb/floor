# The Floor server, without Docker

A production Floor server runs **no Docker**. The daemons are systemd services from Debian's
packages or pinned release binaries. The one container image left, Garage, runs on **Podman** as
a quadlet. Podman has no daemon, and floord drives no containers. Product apps run as
systemd services ([Apps](#apps)).

Everything is in [`deploy/server/`](../deploy/server). `deploy/compose.yml` stays for
development on a laptop.

## What runs

Measured on Debian 13 with nothing connected, as each service's memory (`systemctl show -p
MemoryCurrent`):

| Service | How it runs | Memory |
|---|---|---|
| floord (API, gateway, MQTT broker, the engine for backends) | `floord.service` | 13–60 MB |
| Postgres 17 + TimescaleDB + PostGIS + pgvector | Debian package, `postgresql@17-main` | 134 MB |
| MediaMTX | `mediamtx.service`, pinned binary, only while a project has a camera ([media.md](media.md)) | 42 MB, or none |
| Valkey | Debian package | 5 MB |
| Garage (the projects' files, S3, one copy) | Podman quadlet `garage.service` | ≤ 256 MB; tens of MB idle (Garage's own figures, not yet measured here) |

**Measured again on 2026-12-25**, in containers with this server's settings for 4 GB of memory, a
release build and three projects with databases, as each process's fair share (PSS) after a
restart, idle:

| Part | Memory |
|---|---|
| Postgres, with TimescaleDB in each project's database | 115 MB; 88 MB since floord closes the connections it isn't using |
| floord | 54 MB, of which 14 MB is its data and the rest its program file, which Linux can drop |
| MediaMTX | 33 MB while a project has a camera, else none |
| Garage | 15 MB |
| Valkey | 12 MB |

What moves Postgres: each open connection is about 5 MB, `shared_buffers` costs memory even
empty (128 MB of them instead of 512 MB saves about 20 MB idle), and TimescaleDB adds about 3 MB
for each project's database that has it. floord's pool keeps two idle connections and closes the
rest after 15 s (`floor_core::pool`).

**Gone with Docker:**
- dockerd (148 MB), containerd (80 MB), and a containerd-shim per container (11 MB each);
  Podman's `conmon` takes under 1 MB per container;
- Vector (23 MB).

**Gone, with floord doing their work** (2026-11-15):
- VictoriaMetrics (94 MB, and a steady share of a core scraping every 15 s): floord samples its
  metrics every 30 s into Postgres, and answers PromQL itself
  ([observability.md](observability.md));
- VictoriaLogs (24 MB): the console reads the journal;
- the node exporter (12 MB): floord reads `/proc` and the cgroup tree.

**Gone with maps** (2026-12-07): the routing container (up to 768 MB) and Podman's API
socket, which floord used only to restart it. Routes, place search and basemap tiles are a
product's own backend now. `install.sh` stops both where an earlier install ran them. It
leaves the map data in `/var/lib/floor/maps`: remove it yourself.

**Ubuntu's extras** are turned off too: snapd, multipathd, ModemManager, udisks2, fwupd,
packagekit, networkd-dispatcher and the unattended-upgrades shutdown hook, about 140 MB.
Security updates still come from `apt-daily-upgrade.timer`.

## Installing

On a fresh **Debian 13 (trixie) or Ubuntu 24.04 (noble)**, amd64:

```bash
sudo FLOOR_HOST=usefloor.dev deploy/server/install.sh
```

A self-hosted server usually gets it from a release instead, through the CLI: `floor server
install` (`crates/floor/src/bin/floor/server.rs`; `curl -fsSL https://usefloor.dev/install.sh
| sh -s -- --server` installs the CLI and runs it). It asks for the hostname, the first super
user and the optional parts (SMTP, passkeys, GitHub sign-in, an AI provider), or reads them
from `--config floor-server.toml`. It downloads floord's newest GitHub release
(`.github/workflows/floord-release.yml`: floord, the console and `deploy/server/` in one
tarball), checks its SHA-256 and runs this script from it, which makes that super user
(`FLOOR_ADMIN_EMAIL`, `FLOOR_ADMIN_PASSWORD`, `FLOOR_ADMIN_NAME`) once floord is up, and an
account with the same email and password that owns Floor's own team, for the projects. Then it
writes the optional parts into `floord.env` / `floord.toml`, restarts floord and adds Floor's
email sender. `floor server upgrade` runs it with `FLOOR_UPGRADE=1`
(`site/docs/ship/self-host.md`).

**What it does** (and it's safe to run again):
1. **Packages:**
   - TimescaleDB's apt repository, then Postgres 17 and its extensions;
   - on Ubuntu, Postgres 17, PostGIS and pgvector come from PostgreSQL's own repository;
   - pgBackRest;
   - Valkey (Debian 13), or Redis 7 on Ubuntu 24.04, which has no Valkey (floord speaks to either);
   - Podman with crun and nftables, and ffmpeg.
2. **Release binaries:** MediaMTX, checked against the SHA-256 pinned in the script.
3. **Memory:**
   - Postgres gets an eighth of RAM for shared buffers, and three eighths as its cache estimate;
   - under 6 GB, a 2 GB swap file is added.
4. **Secrets:** once, into `/etc/floor/floord.env` (mode 0600). They are:
   - the master key and the admin token;
   - the Postgres and Valkey passwords;
   - pgBackRest's encryption passphrase.
5. **The `floor` role:** a Postgres superuser, since floord creates each project's database
   and role.
6. **Settings:**
   - Postgres archives WAL to pgBackRest (on this machine, `/var/lib/pgbackrest`, until
     `floor-backups s3` moves the backups to S3) and logs to the journal;
   - Valkey listens on this machine only, with a password, 128 MB and no persistence.
7. **Start:** every service starts, and starts again at boot. `FLOOR_HOST` goes into
   `server.public_url` and the media URL.
8. **WhatsApp** needs nothing on the server: projects' numbers are on Meta's Cloud API, and Meta
   calls `https://<FLOOR_HOST>/v1/whatsapp/webhook/<provider id>` through the gateway
   ([whatsapp.md](whatsapp.md)).

**Fill in what it can't know:**
- **SMTP:** in `/etc/floor/floord.env`, the SMTP URL (Amazon SES's, [messaging.md](messaging.md)).
  Uncomment the line: an empty `FLOORD_…=` line still counts as set, and floord refuses to start.
- **Blob storage** needs nothing filled in: install.sh runs Garage, adds `[data.blob]` to
  `floord.toml` and writes its keys to `floord.env`. It's reached at `files.<floord's hostname>`
  (`files.app.usefloor.dev`; `FLOOR_FILES_HOST` for another): a `*.app.usefloor.dev` DNS record pointing
  at the server covers it, and every other `<name>.app.usefloor.dev` too.
- **`floord.toml`:** in `/etc/floor/floord.toml`.
- **Backups in S3:** `sudo floor-backups s3`, or four secrets in GitHub when GitHub Actions deploys
  this server ([backups.md](backups.md#keep-them-in-s3)). Until
  then they're on the same disk as the data.

Then run `systemctl restart floord`.

**Gateway route:** floord's own hostname needs a gateway route to floord. The gateway gets its
certificate from Let's Encrypt once the route exists and port 80 is reachable:

```bash
floor gateway add app.usefloor.dev --kind floor
```

**Firewall:** open these ports and nothing else. Every other service listens on 127.0.0.1.

| Port | For |
|---|---|
| 22/tcp | SSH (yours, and GitHub Actions' deploys) |
| 80, 443/tcp | the gateway (sites, the API, the console, WHEP) |
| 8883/tcp | MQTTS |
| 8890/udp | SRT, cameras |
| 8189/udp | WebRTC ICE, viewers |

## Deploying from GitHub

After CI passes on `main`, `.github/workflows/deploy.yml`:
1. builds floord (on Ubuntu 24.04, like the server) and the console;
2. sends them over SSH to the `floordeploy` user. That user's key can run only `floor-deploy`;
3. puts Floor's site, docs and the same console on Cloudflare, once the server has the release
   ([cloudflare.md](cloudflare.md)).

`floor-deploy` (in `/usr/local/sbin`) does the rest:
- installs the new floord and console, restarts floord, and waits for `/readyz`;
- **rolls back:** if floord doesn't come up within 60 s, the previous floord, its units and the
  console go back and the deploy fails. Migrations that ran stay: the previous floord starts on
  them (`floor_core::migrate`), so each one must leave the release before it working;
- runs the whole install again when `deploy/server/` changed since the last release, or when
  the workflow is run by hand with mode `full`;
- sets where projects get their addresses (`[deploys] projects_domain` and `trusted_projects` in
  `floord.toml`) and what customers' own domains point at (`[gateway] domains_host`) to what
  `deploy.yml` says, which is where to change them. floord reads the new file
  first (`floord check`) and the old one stays when it wouldn't start with it;
- moves the backups to S3 once the repository has the `FLOOR_BACKUPS_` secrets, and tests a restore;
  the projects' files are copied there too, every hour
  ([backups.md](backups.md#on-a-server-that-github-actions-deploys));
- keeps the last 5 releases in `/var/lib/floor-releases`, and `current` says which commit runs.

**Setting it up once:**
1. Make a key pair for the deploy user. Put its private half in the repository secret
   `FLOOR_DEPLOY_KEY`, the server's address in `FLOOR_DEPLOY_HOST`, and its host key line
   (`ssh-keyscan -t ed25519 <address>`) in `FLOOR_DEPLOY_KNOWN_HOSTS`.
2. On the server: `sudo deploy/server/setup-deploy-access.sh "<the public key line>"`.

A restart takes about a second; devices reconnect on their own, and migrations run at start.

**Moving to a bigger plan:** snapshot the instance in Lightsail, create the bigger plan from
the snapshot, and move the static IP to it. Then run `install.sh` again, which sizes Postgres
for the new memory.

## Signing in to the admin panel

The people who run this Floor sign in at `/admin/login` as super users: a password and a code
from an authenticator app, or a passkey ([accounts.md](accounts.md#super-users-the-admin-panels-own-accounts)).
On the server, as root:

```bash
sudo floor-superuser you@example.com --name "Your Name"      # adds you: prints a link, once, 24 hours
sudo floor-superuser you@example.com                         # a link to choose a new password
sudo floor-superuser you@example.com --forget-authenticator  # and to set up a new authenticator app
```

It runs `floord superuser` with floord's user, config and secrets, so whoever is root here can
always get in. A super user who was disabled is turned back on.

## Signing in to the console

People in a team, Floor's own included, sign in with their email and password, and with a
passkey, a link by email or GitHub once each is set up.

- **Passkeys** are off until `[sign_in] passkeys = true`. They're made for
  `server.public_url`'s hostname, so moving Floor to a new hostname means everyone adds theirs
  again. Each person adds passkeys under **Settings → Sign-in**, from a session (not an access
  token or the admin token).
- **A link by email** works once, for 15 minutes. It needs `[notify] smtp_url` and an email
  sender for all projects (a project's **Messages › Email domains**, or `floor email`). Floor
  sends it straight away and keeps a copy without the link.
- **GitHub** needs a GitHub OAuth app with the callback URL
  `https://<your Floor>/v1/auth/github/callback`. Set the app in `[sign_in.github]`
  (`client_id`, and `client_secret` in `FLOORD_SIGN_IN__GITHUB__CLIENT_SECRET`). The first
  time, a GitHub account is linked to the person whose email matches one of its verified
  emails. After that the link holds, even if the emails change.

When the console runs somewhere else too, add that origin to `[sign_in] console_origins`.

**The admin panel on its own hostname.** `[server] admin_url` (e.g. `https://admin.usefloor.dev`,
or `FLOOR_ADMIN_HOST=admin.usefloor.dev` when install.sh writes the config) moves the console's
`/admin` pages to their own host: there the console opens on `/admin` and keeps only the panel
and the account pages, and `/admin` on the main console sends you over. It is the same floord
serving the same console, so the host needs its own DNS record and gateway route (install.sh
makes the route) - and its origin joins the sign-in origins automatically. The admin API
(`/v1/admin/…`) and super users' tokens then work on that host only, so the floor CLI needs
`FLOOR_ENDPOINT=https://admin.usefloor.dev` for a super user's token. The sign-in itself is
per host, and the accounts are different ones: super users there, teams' people on the console.
A super user's passkey works on the admin host when that is `server.public_url`'s hostname or
under it (`admin.usefloor.dev` under `usefloor.dev`), or when `[sign_in] passkey_rp_id` names
their common parent. Elsewhere, use the password and an authenticator app.

## Logs

Everything logs to the journal (`journalctl -u floord`, `journalctl -u mediamtx`).

The journal is the only log store: the console's log explorer reads it with `journalctl` when
asked (floord is in the `systemd-journal` group). Nothing ships logs anywhere. journald keeps
1 GB and 14 days at most (`/etc/systemd/journald.conf.d/floor.conf`).

Each entry gets the fields the console filters on:
- **`source`:** the container's name, else the service's (`postgres`, `mediamtx`, `garage`). For
  floord's own lines it's the module (`floord.webhooks`);
- **`level`:** from a JSON line's own level, else the first level word in the line, else the
  journal's priority.

## Apps

Product apps and framework backends run without containers: each deployment is an instance of
`floor-app@.service` (`deploy/server/systemd/`), which floord starts and stops. A polkit rule
(`/etc/polkit-1/rules.d/50-floor-apps.rules`) lets the `floor` user manage those units and no
others, so floord never needs root. The sandbox:
- a throwaway user per app (`DynamicUser`, `User=app-<deployment>`) that sees only its own
  processes, the system read-only, no home, a private `/tmp` in
  memory (systemd 256+), no devices, no new privileges, a system-call filter;
- a firewall (`/etc/floor/floor-apps.nft`, loaded by `floor-apps-firewall.service`): on this
  machine an app reaches only Postgres, Valkey and DNS, and never port 25 or the cloud's metadata
  service, and its own port answers on loopback only, where the gateway asks. If Postgres or Valkey listen on other ports, change them there and run
  `systemctl reload floor-apps-firewall`;
- a port of its own from 20000 to 29999, which floord checks before the gateway sends requests
  there ([deploys.md](deploys.md)): keep other services off those ports;
- at most 10,000 log lines per 30 s;
- the app's files read-only at `/app`, and its variables in a file only systemd reads;
- `MemoryMax` (floor.toml's `memory_mb`), a CPU cap and 256 tasks;
- the engine's socket, `/run/floor/link.sock`, for framework backends.

## Functions

Projects' functions ([functions.md](functions.md)) run as instances of `floor-fn@.service`, with a
gVisor sandbox in each. `install-functions.sh`, which install.sh runs, sets up what they need:

- **gVisor, passt** (the sandbox's network) **and Bun**, pinned and checked, in
  `/usr/local/lib/floor`: about 120 MB of downloads the first time;
- **`floor-fn@.service`**, a throwaway user per instance with memory and processor limits, and
  **`floorfn.slice`**, which holds all of them together to 60% of the server's memory;
- **`/run/floorfn`**, a folder in memory for their sockets and settings;
- on Ubuntu, an AppArmor profile that lets gVisor make its sandboxes.

It needs no KVM, so it works on ordinary cloud servers, amd64 and arm64. When it fails, install.sh
goes on and floord starts with functions off, which its log says; run the script again by hand.
`[functions]` in `floord.toml` has the settings: `enabled`, `memory_mb` for all instances together,
and `starts` at the same time.

Podman stays only for Garage, the image Floor runs but doesn't build ([deploys.md](deploys.md)).

**A server that ran OpenWA** (WhatsApp numbers before December 2026) keeps `openwa.service`, its
quadlet, `/etc/floor/openwa.env` and the `openwa-data` volume: install.sh and upgrades leave them
alone, and floord no longer calls OpenWA (the old `[notify.whatsapp]` keys in `floord.toml` and
`FLOORD_NOTIFY__WHATSAPP__*` in `floord.env` are ignored). Once nothing needs the old phone
sessions, an operator can remove them by hand:

```sh
systemctl stop openwa.service
rm /etc/containers/systemd/openwa.container && systemctl daemon-reload
podman volume rm openwa-data          # the linked phones' sessions: gone for good
rm /etc/floor/openwa.env
```

## Hardening

floord runs as `floor` with:
- `ProtectSystem=strict` (it writes only to `/var/lib/floor`);
- no capabilities but `CAP_NET_BIND_SERVICE`, for ports 80, 443 and 8883;
- a memory cap of 1.5 GB.

`systemd-analyze security floord` rates it 4.6 ("OK").

## Restoring onto a new server

Install as above with the same hostname, then `sudo floor-backups restore`:
[backups.md](backups.md#restore-to-a-new-server) has the steps.

## Tested

On 2026-11-14 a Debian 13 server ran `install.sh` from start to end, inside a systemd
container. These worked:
- every service started;
- TimescaleDB 2.32 (with its policies), PostGIS 3.5 and pgvector 0.8;
- floord's migrations, and the gateway on 80, 443 and 8883;
- a quadlet, and a restart through Podman's API (floord no longer uses it);
- journal lines from Postgres, MediaMTX, Valkey and Podman, with their source and level;
- only the four public ports listening beyond 127.0.0.1.
