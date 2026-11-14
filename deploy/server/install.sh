#!/usr/bin/env bash
# Sets up a Floor server on Debian 13 (trixie), amd64, with no Docker: the daemons run as systemd
# services, and the few container images (OpenWA, Valhalla, product apps, previews) run on Podman,
# which has no daemon. Safe to run again: it never overwrites secrets or data. See docs/server.md.
#
#   sudo FLOORD_BIN=./floord CONSOLE_DIR=./console/dist PUBLIC_IP=203.0.113.10 ./install.sh
#
# FLOORD_BIN and CONSOLE_DIR are optional (install or upgrade floord and the console);
# PUBLIC_IP is what WebRTC viewers reach MediaMTX at.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"

# Pinned releases and their SHA-256 (from each project's release checksums).
MEDIAMTX_VERSION=v1.21.2
MEDIAMTX_SHA256=121be6e00397e473a95d83c75f4fcd3819a6af3b0e1a50889cba43ab4fab6a27
VM_VERSION=v1.128.0
VM_SHA256=7d1b75fcb07b50a371aec2574a93cc29c58dea4139d176f04284836854281c01
VL_VERSION=v1.37.0
VL_SHA256=74ae0eacc0694ced83b5e11b7484b84eca126bd22e778dfaddc0c8cb39086936

say() { printf '\n== %s\n' "$*"; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "run as root"
. /etc/os-release
[ "${ID:-}" = debian ] && [ "${VERSION_CODENAME:-}" = trixie ] || die "needs Debian 13 (trixie); this is ${PRETTY_NAME:-unknown}"
[ "$(dpkg --print-architecture)" = amd64 ] || die "needs amd64"

secret() { head -c 96 /dev/urandom | base64 -w0 | tr -d '/+=' | head -c "${1:-40}"; }

say "Packages"
apt-get update -q
apt-get install -y -q ca-certificates curl gnupg
if [ ! -f /usr/share/keyrings/timescaledb.gpg ]; then
    curl -fsSL https://packagecloud.io/timescale/timescaledb/gpgkey | gpg --dearmor -o /usr/share/keyrings/timescaledb.gpg
fi
echo "deb [signed-by=/usr/share/keyrings/timescaledb.gpg] https://packagecloud.io/timescale/timescaledb/debian/ trixie main" \
    > /etc/apt/sources.list.d/timescaledb.list
apt-get update -q
apt-get install -y -q --no-install-recommends \
    postgresql-17 postgresql-17-postgis-3 postgresql-17-pgvector timescaledb-2-postgresql-17 \
    pgbackrest valkey-server podman crun nftables aardvark-dns prometheus-node-exporter ffmpeg

say "The floor user and folders"
id floor >/dev/null 2>&1 || useradd --system --home-dir /var/lib/floor --shell /usr/sbin/nologin floor
install -d -m 0750 -o floor -g floor /var/lib/floor /var/lib/floor/maps /var/lib/floor/recordings
install -d -m 0755 /etc/floor /usr/share/floor

say "MediaMTX, VictoriaMetrics, VictoriaLogs (pinned, checksummed)"
fetch() { # url sha256 binary-in-tarball installed-name
    local tmp; tmp="$(mktemp -d)"
    curl -fsSL -o "$tmp/a.tgz" "$1"
    echo "$2  $tmp/a.tgz" | sha256sum -c --quiet - || die "checksum mismatch for $1"
    tar -xzf "$tmp/a.tgz" -C "$tmp" "$3"
    install -m 0755 "$tmp/$3" "/usr/local/bin/$4"
    rm -rf "$tmp"
}
have() { [ -f "/usr/local/bin/$1.version" ] && [ "$(cat "/usr/local/bin/$1.version")" = "$2" ]; }
if ! have mediamtx "$MEDIAMTX_VERSION"; then
    fetch "https://github.com/bluenviron/mediamtx/releases/download/$MEDIAMTX_VERSION/mediamtx_${MEDIAMTX_VERSION}_linux_amd64.tar.gz" \
        "$MEDIAMTX_SHA256" mediamtx mediamtx
    echo "$MEDIAMTX_VERSION" > /usr/local/bin/mediamtx.version
fi
if ! have victoria-metrics-prod "$VM_VERSION"; then
    fetch "https://github.com/VictoriaMetrics/VictoriaMetrics/releases/download/$VM_VERSION/victoria-metrics-linux-amd64-$VM_VERSION.tar.gz" \
        "$VM_SHA256" victoria-metrics-prod victoria-metrics-prod
    echo "$VM_VERSION" > /usr/local/bin/victoria-metrics-prod.version
fi
if ! have victoria-logs-prod "$VL_VERSION"; then
    fetch "https://github.com/VictoriaMetrics/VictoriaLogs/releases/download/$VL_VERSION/victoria-logs-linux-amd64-$VL_VERSION.tar.gz" \
        "$VL_SHA256" victoria-logs-prod victoria-logs-prod
    echo "$VL_VERSION" > /usr/local/bin/victoria-logs-prod.version
fi

if [ -n "${FLOORD_BIN:-}" ]; then
    say "floord"
    install -m 0755 "$FLOORD_BIN" /usr/local/bin/floord
fi
if [ -n "${CONSOLE_DIR:-}" ]; then
    rm -rf /usr/share/floor/console.new
    cp -r "$CONSOLE_DIR" /usr/share/floor/console.new
    rm -rf /usr/share/floor/console && mv /usr/share/floor/console.new /usr/share/floor/console
fi

say "Secrets (generated once)"
if [ ! -f /etc/floor/floord.env ]; then
    pg_pass="$(secret)"; valkey_pass="$(secret)"; openwa_key="$(secret)"
    master_key="$(head -c 32 /dev/urandom | base64)"
    umask 077
    sed -e "s|^FLOORD_SECURITY__MASTER_KEY=.*|FLOORD_SECURITY__MASTER_KEY=$master_key|" \
        -e "s|^FLOORD_SECURITY__ADMIN_TOKEN=.*|FLOORD_SECURITY__ADMIN_TOKEN=$(secret 48)|" \
        -e "s|PASSWORD@127.0.0.1:5432|$pg_pass@127.0.0.1:5432|" \
        -e "s|:PASSWORD@127.0.0.1:6379|:$valkey_pass@127.0.0.1:6379|" \
        -e "s|^FLOORD_NOTIFY__WHATSAPP__API_KEY=.*|FLOORD_NOTIFY__WHATSAPP__API_KEY=$openwa_key|" \
        -e "s|^FLOORD_NOTIFY__WHATSAPP__WEBHOOK_SECRET=.*|FLOORD_NOTIFY__WHATSAPP__WEBHOOK_SECRET=$(secret)|" \
        "$here/config/floord.env.example" > /etc/floor/floord.env
    printf 'API_MASTER_KEY=%s\n' "$openwa_key" > /etc/floor/openwa.env
    printf 'requirepass %s\n' "$valkey_pass" > /etc/floor/valkey-secret.conf
    printf '%s' "$pg_pass" > /etc/floor/.pg-pass
    umask 022
    echo "wrote /etc/floor/floord.env: fill in blob storage, SMTP and the rest"
fi
chmod 0600 /etc/floor/floord.env /etc/floor/openwa.env

say "Configuration"
[ -f /etc/floor/floord.toml ] || install -m 0644 "$here/config/floord.toml" /etc/floor/floord.toml
install -m 0644 "$here/config/scrape.yml" /etc/floor/scrape.yml
install -m 0644 "$here/config/mediamtx.yml" /etc/floor/mediamtx.yml
if [ -n "${PUBLIC_IP:-}" ]; then
    sed -i "s|^webrtcAdditionalHosts: .*|webrtcAdditionalHosts: [$PUBLIC_IP]|" /etc/floor/mediamtx.yml
fi

say "Postgres 17 + TimescaleDB + PostGIS + pgvector, backed up by pgBackRest"
install -m 0644 "$here/config/postgresql.conf" /etc/postgresql/17/main/conf.d/floor.conf
# floord runs pgbackrest through the server (COPY FROM PROGRAM), which reads its stanza here.
grep -q PGBACKREST_STANZA /etc/postgresql/17/main/environment 2>/dev/null \
    || echo "PGBACKREST_STANZA = 'floor'" >> /etc/postgresql/17/main/environment
install -d -m 0750 -o postgres -g postgres /etc/pgbackrest /etc/pgbackrest/conf.d
[ -f /etc/pgbackrest/pgbackrest.conf ] || install -m 0640 -o postgres -g postgres "$here/config/pgbackrest.conf" /etc/pgbackrest/pgbackrest.conf
systemctl restart postgresql@17-main
if [ -f /etc/floor/.pg-pass ]; then
    # floord is the server's admin: it makes each project's database and role.
    su postgres -c "psql -v ON_ERROR_STOP=1 -q" <<SQL
DO \$\$ BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'floor') THEN
    CREATE ROLE floor LOGIN SUPERUSER PASSWORD '$(cat /etc/floor/.pg-pass)';
  END IF;
END \$\$;
SELECT 'CREATE DATABASE floor OWNER floor' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'floor')\gexec
SQL
    rm -f /etc/floor/.pg-pass
fi

say "Valkey"
install -d -m 0755 /etc/valkey/conf.d
install -m 0644 "$here/config/valkey.conf" /etc/valkey/conf.d/floor.conf
[ -f /etc/floor/valkey-secret.conf ] && install -m 0640 -o root -g valkey /etc/floor/valkey-secret.conf /etc/valkey/conf.d/floor-secret.conf \
    && rm -f /etc/floor/valkey-secret.conf
grep -q '^include /etc/valkey/conf.d/\*.conf' /etc/valkey/valkey.conf \
    || echo 'include /etc/valkey/conf.d/*.conf' >> /etc/valkey/valkey.conf
systemctl restart valkey-server

say "Node exporter (this machine only)"
install -m 0644 "$here/config/node-exporter.default" /etc/default/prometheus-node-exporter
systemctl restart prometheus-node-exporter

say "Podman: the API on demand for floord, and the OpenWA and Valhalla quadlets"
install -d -m 0755 /etc/containers/containers.conf.d /etc/containers/systemd /etc/systemd/system/podman.socket.d
install -m 0644 "$here/podman/containers.conf" /etc/containers/containers.conf.d/floor.conf
install -m 0644 "$here/podman/podman.socket.d-floor.conf" /etc/systemd/system/podman.socket.d/floor.conf
# OpenWA calls floord back at floord's own hostname (server.public_url), through the gateway.
floor_host="$(sed -n -E 's#^public_url = "https?://([^/":]+).*#\1#p' /etc/floor/floord.toml | head -n 1)"
[ -n "$floor_host" ] || die "no server.public_url in /etc/floor/floord.toml"
sed "s|FLOOR_HOST|$floor_host|g" "$here/quadlets/openwa.container" > /etc/containers/systemd/openwa.container
install -m 0644 "$here/quadlets/valhalla.container" /etc/containers/systemd/valhalla.container

say "systemd services"
for u in floord mediamtx victoriametrics victorialogs; do
    install -m 0644 "$here/systemd/$u.service" "/etc/systemd/system/$u.service"
done
systemctl daemon-reload
systemctl enable --now podman.socket victorialogs victoriametrics
systemctl start openwa
# Valhalla needs map data first (floor maps use <version>); it starts once that is there.
[ -e /var/lib/floor/maps/current ] && systemctl start valhalla || true
if [ -x /usr/local/bin/floord ]; then
    systemctl enable --now floord mediamtx
    systemctl restart floord mediamtx
else
    systemctl enable mediamtx
    echo "floord isn't installed yet: run again with FLOORD_BIN=… (then it starts)"
fi

say "Done"
cat <<'EOF'
Open these ports in the firewall (Lightsail: Networking):
  80, 443/tcp    the gateway (sites, API, console, WHEP)
  8883/tcp       MQTTS
  8890/udp       SRT (cameras)
  8189/udp       WebRTC ICE (viewers)
Everything else listens on 127.0.0.1 only.

Check:   systemctl status floord   ·   journalctl -u floord -f   ·   floor status
EOF
