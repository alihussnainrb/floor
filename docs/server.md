# The Floor server, without Docker

A production Floor server runs **no Docker**. The daemons are systemd services from Debian's
packages or pinned release binaries. The few container images left run on **Podman**, which
has no daemon:
- OpenWA and Valhalla, as quadlets;
- product apps and pull-request previews, which floord starts.

Everything is in [`deploy/server/`](../deploy/server). `deploy/compose.yml` stays for
development on a laptop.

## What runs

Measured on Debian 13 with nothing connected, as each service's memory (`systemctl show -p
MemoryCurrent`):

| Service | How it runs | Memory |
|---|---|---|
| floord (API, gateway, MQTT broker, place search, workers) | `floord.service` | 13–60 MB |
| Postgres 17 + TimescaleDB + PostGIS + pgvector | Debian package, `postgresql@17-main` | 134 MB |
| VictoriaMetrics | `victoriametrics.service`, pinned binary | 94 MB |
| OpenWA (WhatsApp) | Podman quadlet `openwa.service` | 75 MB |
| MediaMTX | `mediamtx.service`, pinned binary | 42 MB |
| VictoriaLogs | `victorialogs.service`, pinned binary | 24 MB |
| node exporter | Debian package | 12 MB |
| Valkey | Debian package | 5 MB |
| Podman's API | `podman.socket`: started when floord connects, exits when idle | 0–14 MB |
| Valhalla (routes, once map data is there) | Podman quadlet `valhalla.service` | ≤ 768 MB, about 60 MB in use |

**Gone with Docker:**
- dockerd (148 MB), containerd (80 MB), and a containerd-shim per container (11 MB each);
  Podman's `conmon` takes under 1 MB per container;
- Vector (23 MB): floord ships the journal itself (below).

## Installing

On a fresh Debian 13 (trixie), amd64:

```bash
sudo FLOORD_BIN=./floord CONSOLE_DIR=./console/dist PUBLIC_IP=203.0.113.10 deploy/server/install.sh
```

**What it does** (and it's safe to run again):
1. **Packages:** TimescaleDB's apt repository, then Postgres 17 and its extensions, pgBackRest,
   Valkey, Podman with crun and nftables, the node exporter, and ffmpeg.
2. **Release binaries:** MediaMTX, VictoriaMetrics and VictoriaLogs, each checked against the
   SHA-256 pinned in the script.
3. **Secrets:** once, into `/etc/floor/floord.env` (mode 0600). They are the master key, the
   admin token, and the Postgres, Valkey and OpenWA passwords.
4. **The `floor` role:** a Postgres superuser, since floord creates each project's database
   and role.
5. **Settings:**
   - Postgres archives WAL to pgBackRest and logs to the journal;
   - Valkey listens on this machine only, with a password, 128 MB and no persistence;
   - Podman's socket is open to the `floor` group only.
6. **Start:** every service starts, and starts again at boot.

**Fill in what it can't know:**
- in `/etc/floor/floord.env`, R2's keys and the SMTP URL. Uncomment those lines: an empty
  `FLOORD_…=` line still counts as set, and floord refuses to start;
- in `/etc/floor/floord.toml`, `[data.blob]` and the hostnames;
- `/etc/pgbackrest/pgbackrest.conf` for R2, with the secrets in
  `/etc/pgbackrest/conf.d/secrets.conf`.

Then run `systemctl restart floord`.

**Firewall:** open these ports and nothing else. Every other service listens on 127.0.0.1.

| Port | For |
|---|---|
| 80, 443/tcp | the gateway (sites, the API, the console, WHEP) |
| 8883/tcp | MQTTS |
| 8890/udp | SRT, cameras |
| 8189/udp | WebRTC ICE, viewers |

## Upgrading floord

Build it on CI (`cargo build --release -p floord`) or take a release, then:

```bash
sudo FLOORD_BIN=./floord CONSOLE_DIR=./console/dist deploy/server/install.sh
```

This replaces the binary and the console, and restarts floord. Migrations run at start. A
restart takes about a second; devices reconnect on their own.

## Logs

Everything logs to the journal (`journalctl -u floord`, `journalctl -u openwa`).

floord follows the journal and ships it to VictoriaLogs, so no log agent runs
(`[observability] journal = true`). Each entry gets the fields the console filters on:
- **`source`:** the container's name, else the service's (`postgres`, `mediamtx`, `openwa`);
- **`level`:** from a JSON line's own level, else the first level word in the line, else the
  journal's priority.

Where it got to is kept in `/var/lib/floor/journal.cursor`, so a restart neither loses entries
nor sends them twice. floord's own lines go to VictoriaLogs directly, with more fields, and
are skipped in the journal.

## Containers

floord drives Podman through its Docker-compatible API (`[containers] socket`). Apps and
previews run there:
- each is published on 127.0.0.1;
- previews share a network of their own, kept apart from the rest;
- they have the same limits as before: memory, CPU, 512 processes, no-new-privileges, no
  NET_RAW.

Any engine with Docker's API can take Podman's place by changing the socket. That includes
Kiri, a container engine written in Rust, once it is stable on Linux.

**Checking an engine:** run this against any engine to check the calls floord makes:

```bash
FLOOR_CONTAINER_API=unix:///run/podman/podman.sock cargo run -p floor-deploys --example container_api_check
```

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

`systemd-analyze security floord` rates it 4.6 ("OK"). The Victoria services run with
`DynamicUser`.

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
- journal lines from Postgres, MediaMTX, Valkey and Podman reaching VictoriaLogs with their
  source and level;
- only the four public ports listening beyond 127.0.0.1.
