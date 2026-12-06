# The Floor server, without Docker

A production Floor server runs **no Docker**. The daemons are systemd services from Debian's
packages or pinned release binaries. The few container images left run on **Podman**, which
has no daemon:
- OpenWA and Valhalla, as quadlets;
- product apps, in production and each environment, which floord starts.

Everything is in [`deploy/server/`](../deploy/server). `deploy/compose.yml` stays for
development on a laptop.

## What runs

Measured on Debian 13 with nothing connected, as each service's memory (`systemctl show -p
MemoryCurrent`):

| Service | How it runs | Memory |
|---|---|---|
| floord (API, gateway, MQTT broker, place search, the engine for backends) | `floord.service` | 13–60 MB |
| Postgres 17 + TimescaleDB + PostGIS + pgvector | Debian package, `postgresql@17-main` | 134 MB |
| OpenWA (WhatsApp), only with `FLOOR_WHATSAPP=1`, at most half a core | Podman quadlet `openwa.service` | 75 MB |
| MediaMTX | `mediamtx.service`, pinned binary | 42 MB |
| Valkey | Debian package | 5 MB |
| Podman's API | `podman.socket`: started when floord connects, exits when idle | 0–14 MB |
| Valhalla (routes, once map data is there) | Podman quadlet `valhalla.service` | ≤ 768 MB, about 60 MB in use |
| Garage (the projects' files, S3, one copy) | Podman quadlet `garage.service` | ≤ 256 MB; tens of MB idle (Garage's own figures, not yet measured here) |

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

**Ubuntu's extras** are turned off too: snapd, multipathd, ModemManager, udisks2, fwupd,
packagekit, networkd-dispatcher and the unattended-upgrades shutdown hook, about 140 MB.
Security updates still come from `apt-daily-upgrade.timer`.

## Installing

On a fresh **Debian 13 (trixie) or Ubuntu 24.04 (noble)**, amd64:

```bash
sudo FLOOR_HOST=usefloor.dev deploy/server/install.sh
```

A self-hosted server usually gets it from a release instead: `deploy/install-floord.sh`
downloads floord's newest GitHub release (`.github/workflows/floord-release.yml`: floord, the
console, the docs site and `deploy/server/` in one tarball), checks its SHA-256 and runs this
script from it (`site/docs/ship/self-host.md`).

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
   - the Postgres, Valkey and OpenWA passwords;
   - pgBackRest's encryption passphrase.
5. **The `floor` role:** a Postgres superuser, since floord creates each project's database
   and role.
6. **Settings:**
   - Postgres archives WAL to pgBackRest (on this machine, `/var/lib/pgbackrest`, until R2 is
     set up) and logs to the journal;
   - Valkey listens on this machine only, with a password, 128 MB and no persistence;
   - Podman's socket is open to the `floor` group only.
7. **Start:** every service starts, and starts again at boot. `FLOOR_HOST` goes into
   `server.public_url`, the media URL and OpenWA's callback.

**Fill in what it can't know:**
- **SMTP:** in `/etc/floor/floord.env`, the SMTP URL (Amazon SES's, [messaging.md](messaging.md)).
  Uncomment the line: an empty `FLOORD_…=` line still counts as set, and floord refuses to start.
- **Blob storage** needs nothing filled in: install.sh runs Garage, adds `[data.blob]` to
  `floord.toml` and writes its keys to `floord.env`. It's reached at `files.<floord's hostname>`
  (`files.usefloor.dev`; `FLOOR_FILES_HOST` for another): a `*.usefloor.dev` DNS record pointing
  at the server covers it, and every other `<name>.usefloor.dev` too.
- **`floord.toml`:** in `/etc/floor/floord.toml`, `[maps]` when maps move here.
- **pgBackRest for R2:** `/etc/pgbackrest/pgbackrest.conf`, with the keys in
  `/etc/pgbackrest/conf.d/secrets.conf`.

Then run `systemctl restart floord`.

**Gateway route:** floord's own hostname needs a gateway route to floord. The gateway gets its
certificate from Let's Encrypt once the route exists and port 80 is reachable:

```bash
floor gateway add usefloor.dev --kind floor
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
2. sends them over SSH to the `floordeploy` user. That user's key can run only `floor-deploy`.

`floor-deploy` (in `/usr/local/sbin`) does the rest:
- installs the new floord and console, restarts floord, and waits for `/readyz`;
- **rolls back:** if floord doesn't come up within 60 s, the previous floord and console go back
  and the deploy fails;
- runs the whole install again when `deploy/server/` changed since the last release, or when
  the workflow is run by hand with mode `full`;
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

## Signing in to the console

Operators sign in with a passkey, a link by email, GitHub, or their email and password. The
admin token still works for the first sign-in.

- **Passkeys** need nothing set up. They're made for `server.public_url`'s hostname, so moving
  Floor to a new hostname means everyone adds theirs again. Each operator adds passkeys under
  **Settings → Sign-in**, from a session (not an access token or the admin token).
- **A link by email** works once, for 15 minutes. It needs `[notify] smtp_url` and an email
  sender for all projects (**Messaging → Email senders**). Floor sends it straight away and
  keeps a copy without the link.
- **GitHub** needs a GitHub OAuth app with the callback URL
  `https://<your Floor>/v1/auth/github/callback`. Set the app in `[sign_in.github]`
  (`client_id`, and `client_secret` in `FLOORD_SIGN_IN__GITHUB__CLIENT_SECRET`). The first
  time, a GitHub account is linked to the operator whose email matches one of its verified
  emails. After that the link holds, even if the emails change.

When the console runs somewhere else too, add that origin to `[sign_in] console_origins`.

## Logs

Everything logs to the journal (`journalctl -u floord`, `journalctl -u openwa`).

The journal is the only log store: the console's log explorer reads it with `journalctl` when
asked (floord is in the `systemd-journal` group). Nothing ships logs anywhere. journald keeps
1 GB and 14 days at most (`/etc/systemd/journald.conf.d/floor.conf`).

Each entry gets the fields the console filters on:
- **`source`:** the container's name, else the service's (`postgres`, `mediamtx`, `openwa`). For
  floord's own lines it's the module (`floord.webhooks`);
- **`level`:** from a JSON line's own level, else the first level word in the line, else the
  journal's priority.

## Apps

Product apps and framework backends run without containers: each deployment is an instance of
`floor-app@.service` (`deploy/server/systemd/`), which floord starts and stops. A polkit rule
(`/etc/polkit-1/rules.d/50-floor-apps.rules`) lets the `floor` user manage those units and no
others, so floord never needs root. The sandbox:
- a throwaway user per app (`DynamicUser`), the system read-only, no home, a private `/tmp`, no
  devices, no new privileges, a system-call filter;
- the app's files read-only at `/app`, and its variables in a file only systemd reads;
- `MemoryMax` (floor.toml's `memory_mb`), a CPU cap and 256 tasks;
- the engine's socket, `/run/floor/link.sock`, for framework backends.

Podman stays only for OpenWA and Valhalla, the two images Floor runs but doesn't build
([deploys.md](deploys.md)).

## OpenWA, only where WhatsApp is sent

`install.sh` installs OpenWA's quadlet but leaves it stopped, since it costs 75 MB and some CPU
even with no number linked. Run it with `FLOOR_WHATSAPP=1` to start OpenWA and keep it on at
boot; later runs keep it on. It runs with `CPUQuota=50%`, so it can never take more than half a
core.

## OpenWA's events

floord's API listens on 127.0.0.1, which containers can't reach. OpenWA sends its events to
floord's own hostname instead. Its quadlet maps that hostname to this machine, so events come
in through the gateway, with TLS and the real certificate. `install.sh` takes the hostname from
`server.public_url`, and the hostname needs its gateway route to floord, as it does anyway.

## Hardening

floord runs as `floor` with:
- `ProtectSystem=strict` (it writes only to `/var/lib/floor`);
- no capabilities but `CAP_NET_BIND_SERVICE`, for ports 80, 443 and 8883;
- a memory cap of 1.5 GB.

`systemd-analyze security floord` rates it 4.6 ("OK").

The `floor` group may use Podman's socket, which means root on this machine, as Docker's
socket did. floord needs it to run apps.

## Restoring onto a new server

Follow [backups.md](backups.md#restore-to-a-new-server) with this server's commands:
1. Install as above, with the same `floord.env` and pgBackRest settings.
2. Stop Postgres and empty its data folder:

   ```bash
   sudo systemctl stop floord postgresql@17-main
   sudo -u postgres find /var/lib/postgresql/17/main -mindepth 1 -delete
   ```

3. Restore, then start:

   ```bash
   sudo -u postgres pgbackrest --stanza=floor restore
   sudo systemctl start postgresql@17-main floord
   ```

## Tested

On 2026-11-14 a Debian 13 server ran `install.sh` from start to end, inside a systemd
container. These worked:
- every service started;
- TimescaleDB 2.32 (with its policies), PostGIS 3.5 and pgvector 0.8;
- floord's migrations, and the gateway on 80, 443 and 8883;
- the OpenWA quadlet, and a restart through Podman's API, which floord uses for Valhalla;
- journal lines from Postgres, MediaMTX, Valkey and Podman, with their source and level;
- only the four public ports listening beyond 127.0.0.1.
