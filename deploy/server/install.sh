#!/usr/bin/env bash
# Sets up a Floor server with no Docker: the daemons and the products' apps run as systemd
# services, and the one container image (Garage) runs on Podman, which has no daemon. Debian 13 (trixie) or Ubuntu 24.04 (noble), amd64. Safe to run again: it never
# overwrites secrets or data. See docs/server.md.
#
#   sudo FLOOR_HOST=app.usefloor.dev FLOORD_BIN=./floord CONSOLE_DIR=./console/dist ./install.sh
#
#   FLOOR_HOST   floord's public hostname (server.public_url).
#                Needed the first time; later runs read it from /etc/floor/floord.toml.
#   FLOOR_ADMIN_HOST  optional: the admin panel's own hostname (server.admin_url), e.g.
#                admin.example.com. Unset keeps the /admin pages on FLOOR_HOST.
#   FLOOR_PROJECTS_DOMAIN  optional: give every project an address, <project>.<domain>
#                (deploys.projects_domain; docs/deploys.md, Project addresses). Sets it in
#                floord.toml, also over another one there. Unset leaves the file as it is.
#   FLOOR_TRUSTED_PROJECTS=true
#                with it: the domain may be Floor's own, because every project belongs to people
#                you trust.
#   FLOOR_DOMAINS_HOST  optional: the hostname customers' own domains point at
#                (gateway.domains_host; docs/gateway.md, Customers' own domains). Set the same way.
#   FLOORD_BIN, CONSOLE_DIR
#                install or upgrade floord and the console (optional).
#   PUBLIC_IP    what WebRTC viewers reach MediaMTX at (default: this machine's public address).
#   FLOOR_UPGRADE=1
#                only floord, the console and floord's unit: what a deploy changes. floord is
#                restarted and checked; if it doesn't come up, the previous one goes back.
#   FLOOR_ADMIN_EMAIL, FLOOR_ADMIN_PASSWORD, FLOOR_ADMIN_NAME
#                make this super user once floord is up, and their account in Floor's own team (a
#                password of 10 characters or more; the name defaults to the email's part before
#                @). Already there: left as it is.
set -euo pipefail

# The super user to make, kept from the programs this script runs (su keeps the environment).
admin_email="${FLOOR_ADMIN_EMAIL:-}"
admin_name="${FLOOR_ADMIN_NAME:-}"
admin_password="${FLOOR_ADMIN_PASSWORD:-}"
unset FLOOR_ADMIN_EMAIL FLOOR_ADMIN_NAME FLOOR_ADMIN_PASSWORD

here="$(cd "$(dirname "$0")" && pwd)"

# A release for one server brings that server's own settings (deploy.yml writes them).
if [ -f "$here/deploy.env" ]; then
    . "$here/deploy.env"
fi

# And the bucket its backups go to, with the key to it: read once, and never left on the disk.
backups_bucket='' backups_region='' backups_key_id='' backups_key_secret='' backups_password=''
if [ -f "$here/backups.env" ]; then
    while IFS= read -r line; do
        case "$line" in
            BUCKET=*) backups_bucket="${line#*=}" ;;
            REGION=*) backups_region="${line#*=}" ;;
            KEY_ID=*) backups_key_id="${line#*=}" ;;
            KEY_SECRET=*) backups_key_secret="${line#*=}" ;;
            RECOVERY_PASSWORD=*) backups_password="${line#*=}" ;;
        esac
    done < "$here/backups.env"
    rm -f "$here/backups.env"
fi

# Pinned releases and their SHA-256 (from each project's release checksums).
MEDIAMTX_VERSION=v1.21.2
MEDIAMTX_SHA256=121be6e00397e473a95d83c75f4fcd3819a6af3b0e1a50889cba43ab4fab6a27

say() { printf '\n== %s\n' "$*"; }
die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "run as root"
. /etc/os-release
case "${ID:-}:${VERSION_CODENAME:-}" in
    debian:trixie) distro=debian ;;
    ubuntu:noble) distro=ubuntu ;;
    *) die "needs Debian 13 (trixie) or Ubuntu 24.04 (noble); this is ${PRETTY_NAME:-unknown}" ;;
esac
[ "$(dpkg --print-architecture)" = amd64 ] || die "needs amd64"

secret() { head -c 96 /dev/urandom | base64 -w0 | tr -d '/+=' | head -c "${1:-40}"; }

# --------------------------------------------------------------------------------- floord itself
install_floord() {
    if [ -n "${FLOORD_BIN:-}" ]; then
        say "floord"
        if [ -x /usr/local/bin/floord ]; then
            cp -p /usr/local/bin/floord /usr/local/bin/floord.prev
            # And the units it runs apps with: apps don't start with another floord's.
            rm -rf /etc/floor/units.prev
            install -d -m 0755 /etc/floor/units.prev
            for unit in floord.service floor-app@.service floor-migrate@.service; do
                if [ -f "/etc/systemd/system/$unit" ]; then
                    cp -p "/etc/systemd/system/$unit" /etc/floor/units.prev/
                fi
            done
        fi
        install -m 0755 "$FLOORD_BIN" /usr/local/bin/floord.new
        mv -f /usr/local/bin/floord.new /usr/local/bin/floord
    fi
    if [ -n "${CONSOLE_DIR:-}" ]; then
        rm -rf /usr/share/floor/console.new
        cp -r "$CONSOLE_DIR" /usr/share/floor/console.new
        rm -rf /usr/share/floor/console.prev
        [ -d /usr/share/floor/console ] && mv /usr/share/floor/console /usr/share/floor/console.prev
        mv /usr/share/floor/console.new /usr/share/floor/console
    fi
    # floord serves no docs (they're on Floor's own site): the folder earlier releases put here goes.
    rm -rf /usr/share/floor/docs /usr/share/floor/docs.prev /usr/share/floor/docs.new
    install -m 0644 "$here/systemd/floord.service" /etc/systemd/system/floord.service
    install -m 0755 "$here/floor-deploy" /usr/local/sbin/floor-deploy
    install -m 0755 "$here/floor-superuser" /usr/local/sbin/floor-superuser
    install -m 0755 "$here/floor-backups" /usr/local/sbin/floor-backups
    # Apps: each deployment a sandboxed floor-app@ instance, which floord (as floor) may start
    # and stop, and no other unit.
    install -m 0644 "$here/systemd/floor-app@.service" /etc/systemd/system/floor-app@.service
    install -m 0644 "$here/systemd/floor-migrate@.service" /etc/systemd/system/floor-migrate@.service
    # What apps may reach: Postgres, Valkey and DNS on this machine, not floord's internal port,
    # the broker, MediaMTX, Garage, other apps, port 25 or the cloud's metadata service.
    install -m 0644 "$here/config/floor-apps.nft" /etc/floor/floor-apps.nft
    install -m 0644 "$here/systemd/floor-apps-firewall.service" /etc/systemd/system/floor-apps-firewall.service
    install -d -m 0755 /etc/polkit-1/rules.d
    install -m 0644 "$here/config/floor-apps.rules" /etc/polkit-1/rules.d/50-floor-apps.rules
    # Functions: gVisor and Bun, and the floor-fn@ units. A server that can't download them now
    # still gets this floord, which says that functions are off.
    "$here/install-functions.sh" ||
        echo "functions aren't set up: run $here/install-functions.sh again (floord works without)" >&2
    # The engine: framework backends connect to it at /run/floor/link.sock.
    if [ -f /etc/floor/floord.toml ] && ! grep -q '^\[engine\]' /etc/floor/floord.toml; then
        printf '\n# Framework backends connect here (docs/engine.md).\n[engine]\nlisten = "unix:/run/floor/link.sock"\n' \
            >> /etc/floor/floord.toml
    fi
    # MediaMTX runs only while a project has a camera: floord starts and stops it. For one that
    # always runs, unit = "" under [media], and systemctl enable --now mediamtx.
    if [ -f /etc/floor/floord.toml ] && grep -q '^\[media\]' /etc/floor/floord.toml &&
        ! sed -n '/^\[media\]/,/^\[/p' /etc/floor/floord.toml | grep -q '^unit *='; then
        sed -i '/^\[media\]/a # floord runs MediaMTX only while a project has a camera.\nunit = "mediamtx.service"' \
            /etc/floor/floord.toml
    fi
    if grep -q '^unit = "mediamtx.service"' /etc/floor/floord.toml 2>/dev/null; then
        systemctl disable mediamtx >/dev/null 2>&1 || true
    fi
    systemctl daemon-reload
    systemctl enable floor-apps-firewall.service >/dev/null
    systemctl restart floor-apps-firewall.service
}

# Set one section's settings in floord.toml. floord reads the new file first: one it wouldn't start
# with is never put in place.
toml_changed=
set_in_toml() { # section, the keys to replace (a|b), the lines to put there, what they do
    local toml=/etc/floor/floord.toml
    awk -v section="$1" -v keys="$2" -v lines="$3" '
        /^[ \t]*\[/ { here = ($0 ~ "^[ \t]*\\[" section "\\]") }
        here && $0 ~ "^[ \t]*(" keys ")[ \t]*=" { next }
        { print }
        /^[ \t]*\[/ && here { print lines; done = 1 }
        END { if (!done) print "\n[" section "]\n" lines }
    ' "$toml" > "$toml.new"
    if cmp -s "$toml" "$toml.new"; then
        rm -f "$toml.new"
        return 0
    fi
    chmod --reference="$toml" "$toml.new"
    chown --reference="$toml" "$toml.new"
    if ! systemd-run --quiet --pipe --wait --collect --service-type=exec \
        -p User=floor -p Group=floor -p EnvironmentFile=/etc/floor/floord.env \
        /usr/local/bin/floord --config "$toml.new" check; then
        rm -f "$toml.new"
        echo "floord.toml: left as it was, because floord wouldn't start with $4" >&2
        return 0
    fi
    # The file from before this run, whatever it changes.
    [ -n "$toml_changed" ] || cp -p "$toml" "$toml.prev"
    mv -f "$toml.new" "$toml"
    toml_changed=1
    echo "floord.toml: $4"
}

set_projects_domain() { # domain trusted
    local lines="projects_domain = \"$1\""
    if [ "$2" = true ]; then
        lines="$lines
trusted_projects = true"
    fi
    set_in_toml deploys 'projects_domain|trusted_projects' "$lines" "projects at *.$1"
}

# Restart floord and wait for it to answer; put the previous binary, and the settings this run
# changed, back if it doesn't.
restart_floord() {
    systemctl daemon-reload
    systemctl enable floord >/dev/null 2>&1
    systemctl restart floord
    for _ in $(seq 60); do
        if curl -fsS -o /dev/null http://127.0.0.1:8080/readyz; then
            echo "floord is up"
            return 0
        fi
        sleep 1
    done
    echo "floord didn't come up in 60 s:" >&2
    journalctl -u floord -n 30 --no-pager -o cat >&2 || true
    if [ -n "$toml_changed" ]; then
        echo "putting the previous floord.toml back" >&2
        cp -p /etc/floor/floord.toml.prev /etc/floor/floord.toml
    fi
    if [ -x /usr/local/bin/floord.prev ]; then
        echo "putting the previous floord back" >&2
        cp -p /usr/local/bin/floord.prev /usr/local/bin/floord
        if [ -d /etc/floor/units.prev ]; then
            cp -p /etc/floor/units.prev/*.service /etc/systemd/system/
            systemctl daemon-reload
        fi
        if [ -d /usr/share/floor/console.prev ]; then
            rm -rf /usr/share/floor/console && cp -r /usr/share/floor/console.prev /usr/share/floor/console
        fi
        # One from before floord ran MediaMTX itself needs it running; a newer one stops it again.
        systemctl enable --now mediamtx >/dev/null 2>&1 || true
        systemctl restart floord
    fi
    return 1
}

# A JSON string, for the bodies sent to floord.
json_str() {
    local s=$1
    s=${s//\\/\\\\}
    s=${s//\"/\\\"}
    s=${s//$'\t'/\\t}
    s=${s//$'\n'/\\n}
    s=${s//$'\r'/\\r}
    printf '"%s"' "$s"
}

# The first person (FLOOR_ADMIN_EMAIL…): a super user for the admin panel, made by floord itself,
# and an account in Floor's own team for the projects, through the API with the admin token. Two
# accounts with one email and password: the admin panel's also asks for a second factor.
make_admin() {
    [ -n "$admin_email" ] || return 0
    say "The super user"
    if [ -z "$admin_password" ]; then
        echo "FLOOR_ADMIN_EMAIL without FLOOR_ADMIN_PASSWORD: none made (sudo floor-superuser $admin_email --name NAME prints a link)"
        return 0
    fi
    local token body code answer host name
    name="${admin_name:-${admin_email%%@*}}"
    # The password on standard input: on a command line it would show in ps.
    printf '%s' "$admin_password" | /usr/local/sbin/floor-superuser "$admin_email" --name "$name" --password-stdin ||
        echo "couldn't make the super user: run sudo floor-superuser $admin_email --name NAME for a link"
    token="$(sed -n 's/^FLOORD_SECURITY__ADMIN_TOKEN=//p' /etc/floor/floord.env)"
    body="{\"email\": $(json_str "$admin_email"), \"name\": $(json_str "$name"), \"org\": \"floor\", \"team_role\": \"owner\", \"password\": $(json_str "$admin_password")}"
    answer="$(mktemp)"
    code="$(printf '%s' "$body" | curl -s -o "$answer" -w '%{http_code}' -X POST http://127.0.0.1:8080/v1/admin/users \
        -H "authorization: Bearer $token" -H 'content-type: application/json' --data-binary @- || true)"
    host="$(sed -n -E 's#^public_url = "(https?://[^"]+)".*#\1#p' /etc/floor/floord.toml | head -n 1)"
    case "$code" in
        201) echo "$admin_email is in Floor's team: sign in at ${host:-this Floor} for the projects" ;;
        409) echo "$admin_email has an account for the projects already: left as it is" ;;
        *) echo "couldn't make $admin_email's account for the projects (HTTP $code): $(cat "$answer")"
           echo "add it in the admin panel under People" ;;
    esac
    rm -f "$answer"
}

if [ "${FLOOR_UPGRADE:-}" = 1 ]; then
    [ -f /etc/floor/floord.toml ] || die "not installed yet: run install.sh without FLOOR_UPGRADE first"
    install -d -m 0755 /usr/share/floor
    install_floord
    restart_floord || exit 1
    make_admin
    exit 0
fi

# ------------------------------------------------------------------------------- the whole server
floor_host="${FLOOR_HOST:-}"
if [ -z "$floor_host" ] && [ -f /etc/floor/floord.toml ]; then
    floor_host="$(sed -n -E 's#^public_url = "https?://([^/":]+).*#\1#p' /etc/floor/floord.toml | head -n 1)"
fi
[ -n "$floor_host" ] || die "set FLOOR_HOST (floord's public hostname) the first time"
# Where clients upload and download the projects' files (signed URLs to Garage, through the
# gateway): files.<floord's hostname> (files.app.usefloor.dev, covered by a *.app.usefloor.dev DNS record)
# unless FLOOR_FILES_HOST says otherwise. Its own hostname, so a stored file can never act as
# the console.
files_host="${FLOOR_FILES_HOST:-files.$floor_host}"
# The admin panel's own hostname (the console's /admin pages), if wanted: explicit, because
# admin.$floor_host would be admin.app.example.com when floord is at app.example.com.
admin_host="${FLOOR_ADMIN_HOST:-}"

say "Packages"
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q ca-certificates curl gnupg
# TimescaleDB's own repository (the build with its policies, for retention and compression).
if [ ! -f /usr/share/keyrings/timescaledb.gpg ]; then
    curl -fsSL https://packagecloud.io/timescale/timescaledb/gpgkey | gpg --dearmor -o /usr/share/keyrings/timescaledb.gpg
fi
echo "deb [signed-by=/usr/share/keyrings/timescaledb.gpg] https://packagecloud.io/timescale/timescaledb/$distro/ $VERSION_CODENAME main" \
    > /etc/apt/sources.list.d/timescaledb.list
# Ubuntu 24.04 ships Postgres 16: Postgres 17 (and its PostGIS and pgvector) from PostgreSQL's.
if [ "$distro" = ubuntu ]; then
    if [ ! -f /usr/share/keyrings/postgresql.gpg ]; then
        curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc | gpg --dearmor -o /usr/share/keyrings/postgresql.gpg
    fi
    echo "deb [signed-by=/usr/share/keyrings/postgresql.gpg] https://apt.postgresql.org/pub/repos/apt $VERSION_CODENAME-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list
fi
apt-get update -q
# Valkey where the distribution has it (Debian 13); Redis 7 otherwise, which floord speaks to alike.
if apt-cache show valkey-server >/dev/null 2>&1; then
    kv=valkey; kv_pkg=valkey-server; kv_conf=/etc/valkey/valkey.conf; kv_unit=valkey-server
else
    kv=redis; kv_pkg=redis-server; kv_conf=/etc/redis/redis.conf; kv_unit=redis-server
fi
apt-get install -y -q --no-install-recommends \
    postgresql-17 postgresql-17-postgis-3 postgresql-17-pgvector timescaledb-2-postgresql-17 \
    pgbackrest "$kv_pkg" podman crun nftables aardvark-dns ffmpeg polkitd

say "Ubuntu extras Floor doesn't use"
# A cloud image starts snapd, multipath, ModemManager and the like: around 140 MB and some CPU
# for nothing on a server. Security updates still come from apt-daily-upgrade.timer.
if [ "$distro" = ubuntu ]; then
    for u in snapd.service snapd.socket snapd.seeded.service multipathd.service multipathd.socket \
        ModemManager.service udisks2.service fwupd.service packagekit.service \
        networkd-dispatcher.service unattended-upgrades.service; do
        systemctl disable --now "$u" >/dev/null 2>&1 || true
    done
    systemctl mask multipathd.service multipathd.socket >/dev/null 2>&1 || true
    # snapd goes too, unless a snap other than its own base snaps is installed.
    if dpkg -s snapd >/dev/null 2>&1 \
        && ! snap list 2>/dev/null | awk 'NR > 1 && $1 !~ /^(core[0-9]*|snapd|lxd)$/' | grep -q .; then
        apt-get purge -y -q snapd >/dev/null && rm -rf /snap /var/snap /var/lib/snapd
    fi
fi

say "Swap (on machines under 6 GB)"
mem_mb=$(awk '/MemTotal/ {print int($2 / 1024)}' /proc/meminfo)
if [ "$mem_mb" -lt 6000 ] && ! swapon --show | grep -q .; then
    fallocate -l 2G /swapfile && chmod 600 /swapfile && mkswap -q /swapfile && swapon /swapfile
    grep -q '^/swapfile' /etc/fstab || echo '/swapfile none swap sw 0 0' >> /etc/fstab
    echo "2 GB swap at /swapfile"
fi

say "The floor user and folders"
id floor >/dev/null 2>&1 || useradd --system --home-dir /var/lib/floor --shell /usr/sbin/nologin floor
install -d -m 0750 -o floor -g floor /var/lib/floor /var/lib/floor/recordings
install -d -m 0755 /etc/floor /usr/share/floor

say "MediaMTX (pinned, checksummed)"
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

install_floord

say "Secrets (generated once)"
if [ ! -f /etc/floor/floord.env ]; then
    pg_pass="$(secret)"; kv_pass="$(secret)"
    master_key="$(head -c 32 /dev/urandom | base64)"
    umask 077
    sed -e "s|^FLOORD_SECURITY__MASTER_KEY=.*|FLOORD_SECURITY__MASTER_KEY=$master_key|" \
        -e "s|^FLOORD_SECURITY__ADMIN_TOKEN=.*|FLOORD_SECURITY__ADMIN_TOKEN=$(secret 48)|" \
        -e "s|PASSWORD@127.0.0.1:5432|$pg_pass@127.0.0.1:5432|" \
        -e "s|:PASSWORD@127.0.0.1:6379|:$kv_pass@127.0.0.1:6379|" \
        "$here/config/floord.env.example" > /etc/floor/floord.env
    printf 'requirepass %s\n' "$kv_pass" > /etc/floor/kv-secret.conf
    printf '%s' "$pg_pass" > /etc/floor/.pg-pass
    printf 'repo1-cipher-pass=%s\n' "$(secret 64)" > /etc/floor/pgbackrest-secret.conf
    umask 022
    echo "wrote /etc/floor/floord.env: fill in blob storage, SMTP and the rest"
fi
if [ ! -f /etc/floor/garage.env ]; then
    umask 077
    printf 'GARAGE_RPC_SECRET=%s\nGARAGE_ADMIN_TOKEN=%s\n' \
        "$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')" "$(secret 48)" > /etc/floor/garage.env
    umask 022
fi
chmod 0600 /etc/floor/floord.env /etc/floor/garage.env

say "Configuration"
if [ ! -f /etc/floor/floord.toml ]; then
    sed "s|FLOOR_HOST|$floor_host|g" "$here/config/floord.toml" > /etc/floor/floord.toml
    chmod 0644 /etc/floor/floord.toml
fi
# The admin panel's hostname: set once, kept across runs (the file is hand-maintained after).
if [ -n "$admin_host" ] && ! grep -q '^admin_url' /etc/floor/floord.toml; then
    sed -i "/^\[server\]/a admin_url = \"https://$admin_host\"" /etc/floor/floord.toml
    echo "floord.toml: the admin panel is at https://$admin_host"
fi
# Keys of the metrics and log servers floord no longer uses.
sed -i -E '/^(metrics_listen|victoriametrics_url|victorialogs_url|grafana_url|journal|journal_units|journal_cursor|ship_logs) *=/d' \
    /etc/floor/floord.toml
install -m 0644 "$here/config/mediamtx.yml" /etc/floor/mediamtx.yml
install -m 0644 "$here/config/garage.toml" /etc/floor/garage.toml
install -d -m 0700 /var/lib/garage
public_ip="${PUBLIC_IP:-$(curl -fsS -m 5 https://checkip.amazonaws.com 2>/dev/null | tr -d '[:space:]' || true)}"
if [ -n "$public_ip" ]; then
    sed -i "s|^webrtcAdditionalHosts: .*|webrtcAdditionalHosts: [$public_ip]|" /etc/floor/mediamtx.yml
fi

say "Postgres 17 + TimescaleDB + PostGIS + pgvector, backed up by pgBackRest"
# Sized from this machine's memory: it shares it with floord and the rest, so an eighth for
# shared buffers (at least 256 MB) and three eighths as the cache estimate.
shared_mb=$(( mem_mb / 8 )); [ "$shared_mb" -lt 256 ] && shared_mb=256
cache_mb=$(( mem_mb * 3 / 8 ))
sed -e "s|@SHARED_BUFFERS@|${shared_mb}MB|" -e "s|@EFFECTIVE_CACHE@|${cache_mb}MB|" \
    "$here/config/postgresql.conf" > /etc/postgresql/17/main/conf.d/floor.conf
# floord runs pgbackrest through the server (COPY FROM PROGRAM), which reads its stanza here.
grep -q PGBACKREST_STANZA /etc/postgresql/17/main/environment 2>/dev/null \
    || echo "PGBACKREST_STANZA = 'floor'" >> /etc/postgresql/17/main/environment
install -d -m 0750 -o postgres -g postgres /etc/pgbackrest /etc/pgbackrest/conf.d /var/lib/pgbackrest
[ -f /etc/pgbackrest/pgbackrest.conf ] || install -m 0640 -o postgres -g postgres "$here/config/pgbackrest.conf" /etc/pgbackrest/pgbackrest.conf
if [ -f /etc/floor/pgbackrest-secret.conf ]; then
    { echo "[global]"; cat /etc/floor/pgbackrest-secret.conf; } > /etc/pgbackrest/conf.d/secrets.conf
    chown postgres:postgres /etc/pgbackrest/conf.d/secrets.conf && chmod 0600 /etc/pgbackrest/conf.d/secrets.conf
    rm -f /etc/floor/pgbackrest-secret.conf
fi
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
# The backup repository exists before WAL is archived to it (floord also makes it when it starts).
su postgres -c "pgbackrest --stanza=floor stanza-create" >/dev/null 2>&1 || true

say "$kv (caches, rate limits, pub/sub)"
kv_dir="$(dirname "$kv_conf")/conf.d"
install -d -m 0755 "$kv_dir"
install -m 0644 "$here/config/valkey.conf" "$kv_dir/floor.conf"
if [ -f /etc/floor/kv-secret.conf ]; then
    install -m 0640 -o root -g "$kv" /etc/floor/kv-secret.conf "$kv_dir/floor-secret.conf"
    rm -f /etc/floor/kv-secret.conf
fi
grep -q "^include $kv_dir/\*.conf" "$kv_conf" || echo "include $kv_dir/*.conf" >> "$kv_conf"
systemctl restart "$kv_unit"

say "The journal: where every log on this machine is kept, and read from"
# 1 GB and 14 days at most; the console's log explorer reads the last 7.
install -d -m 0755 /etc/systemd/journald.conf.d
install -m 0644 "$here/config/journald.conf" /etc/systemd/journald.conf.d/floor.conf
systemctl restart systemd-journald

say "Gone: VictoriaMetrics, VictoriaLogs and the node exporter (floord does their work)"
for u in victoriametrics victorialogs prometheus-node-exporter; do
    systemctl disable --now "$u" >/dev/null 2>&1 || true
done
rm -f /etc/systemd/system/victoriametrics.service /etc/systemd/system/victorialogs.service \
    /usr/local/bin/victoria-metrics-prod* /usr/local/bin/victoria-logs-prod* /etc/floor/scrape.yml
if dpkg -s prometheus-node-exporter >/dev/null 2>&1; then
    apt-get purge -y -q prometheus-node-exporter >/dev/null
fi
# Their data (systemd's DynamicUser keeps it under /var/lib/private).
rm -rf /var/lib/private/victoriametrics /var/lib/private/victorialogs /var/lib/victoriametrics \
    /var/lib/victorialogs

say "Podman: the Garage quadlet"
install -d -m 0755 /etc/containers/containers.conf.d /etc/containers/systemd
install -m 0644 "$here/podman/containers.conf" /etc/containers/containers.conf.d/floor.conf
# WhatsApp goes through Meta's Cloud API now (docs/whatsapp.md): nothing runs here for it. An
# openwa.service an earlier install set up is left as it is, with its openwa-data volume; see
# docs/server.md for taking it away.
# Maps left Floor (routes, search and tiles are a product's own backend now): stop Valhalla
# where an earlier install ran it. Its map data in /var/lib/floor/maps is left for you to remove.
if [ -f /etc/containers/systemd/valhalla.container ]; then
    systemctl stop valhalla 2>/dev/null || true
    rm -f /etc/containers/systemd/valhalla.container
fi
install -m 0644 "$here/quadlets/garage.container" /etc/containers/systemd/garage.container

say "systemd services"
install -m 0644 "$here/systemd/mediamtx.service" /etc/systemd/system/mediamtx.service
systemctl daemon-reload
# floord no longer drives containers (Valhalla was the last): its Podman API socket goes.
if [ -f /etc/systemd/system/podman.socket.d/floor.conf ]; then
    systemctl disable --now podman.socket 2>/dev/null || true
    rm -f /etc/systemd/system/podman.socket.d/floor.conf
    systemctl daemon-reload
fi
# Not enabled: floord starts it once a project has a camera.
if ! grep -q '^unit = "mediamtx.service"' /etc/floor/floord.toml; then
    systemctl enable mediamtx
fi

say "Garage: the projects' files"
systemctl start garage || echo "Garage didn't start yet (its image pull can take a while): systemctl status garage"
garage() { podman exec -e RUST_LOG=warn garage /garage "$@"; }
for _ in $(seq 120); do garage status >/dev/null 2>&1 && break; sleep 2; done
if garage status >/dev/null 2>&1; then
    # One node, one zone; the capacity only weighs nodes against each other.
    if garage status 2>/dev/null | grep -q 'NO ROLE ASSIGNED'; then
        node="$(garage status | awk '/^[0-9a-f]{16}/ {print $1; exit}')"
        garage layout assign -z floor -c 100G "$node" >/dev/null
        garage layout apply --version 1 >/dev/null
        echo "Garage's layout made"
    fi
    garage bucket info floor >/dev/null 2>&1 || garage bucket create floor >/dev/null
    # floord's key, once: written to floord.env, which floord reads.
    if ! grep -q '^FLOORD_DATA__BLOB__ACCESS_KEY_ID=..' /etc/floor/floord.env; then
        out="$(garage key create floord)"
        key_id="$(printf '%s\n' "$out" | sed -n -E 's/^Key ID: *(GK[0-9a-f]+).*/\1/p' | head -n 1)"
        key_secret="$(printf '%s\n' "$out" | sed -n -E 's/^Secret key: *([0-9a-f]+).*/\1/p' | head -n 1)"
        [ -n "$key_id" ] && [ -n "$key_secret" ] || die "couldn't read Garage's new key: $out"
        garage bucket allow --read --write --owner floor --key "$key_id" >/dev/null
        sed -i -E '/^#? *FLOORD_DATA__BLOB__(ACCESS_KEY_ID|SECRET_ACCESS_KEY)=/d' /etc/floor/floord.env
        printf 'FLOORD_DATA__BLOB__ACCESS_KEY_ID=%s\nFLOORD_DATA__BLOB__SECRET_ACCESS_KEY=%s\n' \
            "$key_id" "$key_secret" >> /etc/floor/floord.env
        echo "Garage's key for floord made"
    fi
    # Browsers upload straight to it with URLs floord signs: any origin may, each URL is signed.
    key_id="$(sed -n 's/^FLOORD_DATA__BLOB__ACCESS_KEY_ID=//p' /etc/floor/floord.env)"
    key_secret="$(sed -n 's/^FLOORD_DATA__BLOB__SECRET_ACCESS_KEY=//p' /etc/floor/floord.env)"
    cors='<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedMethod>HEAD</AllowedMethod><AllowedMethod>PUT</AllowedMethod><AllowedMethod>POST</AllowedMethod><AllowedHeader>*</AllowedHeader><ExposeHeader>ETag</ExposeHeader><MaxAgeSeconds>3600</MaxAgeSeconds></CORSRule></CORSConfiguration>'
    md5="$(printf '%s' "$cors" | openssl dgst -md5 -binary | base64)"
    curl -fsS -o /dev/null --aws-sigv4 "aws:amz:garage:s3" --user "$key_id:$key_secret" \
        -X PUT "http://127.0.0.1:3900/floor?cors" -H "content-md5: $md5" \
        -H 'content-type: application/xml' --data-binary "$cors" ||
        echo "couldn't set the bucket's CORS rule: browsers can't upload until it's set"
    # floord's side: a [data.blob] section, once (floord.toml is the server's own after the first run).
    if ! grep -q '^\[data\.blob\]' /etc/floor/floord.toml; then
        cat >> /etc/floor/floord.toml <<EOF

# Blob storage: Garage on this server (install.sh). Clients reach it at $files_host.
[data.blob]
provider = "Garage (this server)"
endpoint = "http://127.0.0.1:3900"
public_endpoint = "https://$files_host"
region = "garage"
bucket = "floor"
path_style = true
EOF
        echo "floord.toml: blob storage on Garage, at $files_host"
    elif grep -q '^provider = "Garage (this server)"' /etc/floor/floord.toml &&
        ! grep -q "^public_endpoint = \"https://$files_host\"" /etc/floor/floord.toml; then
        # The files hostname changed: Garage's section follows it.
        sed -i -E "/^\[data\.blob\]/,/^\[/ s#^public_endpoint = \"https://[^\"]*\"#public_endpoint = \"https://$files_host\"#" /etc/floor/floord.toml
        echo "floord.toml: blob storage now at $files_host"
    fi
else
    echo "Garage isn't answering yet: run install.sh again once it's up (systemctl status garage)"
fi

if [ -x /usr/local/bin/floord ]; then
    if [ -n "${FLOOR_PROJECTS_DOMAIN:-}" ]; then
        set_projects_domain "$FLOOR_PROJECTS_DOMAIN" "${FLOOR_TRUSTED_PROJECTS:-}"
    fi
    if [ -n "${FLOOR_DOMAINS_HOST:-}" ]; then
        set_in_toml gateway domains_host "domains_host = \"$FLOOR_DOMAINS_HOST\"" \
            "customers' domains pointing at $FLOOR_DOMAINS_HOST"
    fi
    restart_floord
    # With this version and settings, where it runs.
    systemctl try-restart mediamtx
    # floord's own hostname is a gateway route to floord (the console, the API, sign-in): with it,
    # the gateway asks Let's Encrypt for its certificate. Already there: 409, nothing changes.
    admin_token="$(sed -n 's/^FLOORD_SECURITY__ADMIN_TOKEN=//p' /etc/floor/floord.env)"
    code="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8080/v1/admin/domains/routes \
        -H "authorization: Bearer $admin_token" -H 'content-type: application/json' \
        -d "{\"hostname\": \"$floor_host\", \"kind\": \"floor\"}" || true)"
    case "$code" in
        201) echo "gateway route for $floor_host made" ;;
        409) echo "gateway route for $floor_host already there" ;;
        *) echo "couldn't make the gateway route for $floor_host (HTTP $code): floor gateway add $floor_host --kind floor" ;;
    esac
    if [ -n "$admin_host" ]; then
        code="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8080/v1/admin/domains/routes \
            -H "authorization: Bearer $admin_token" -H 'content-type: application/json' \
            -d "{\"hostname\": \"$admin_host\", \"kind\": \"floor\"}" || true)"
        case "$code" in
            201) echo "gateway route for $admin_host made (point its DNS at this server)" ;;
            409) echo "gateway route for $admin_host already there" ;;
            *) echo "couldn't make the gateway route for $admin_host (HTTP $code): floor gateway add $admin_host --kind floor" ;;
        esac
    fi
    # The files hostname: Garage's S3 API, for signed uploads and downloads.
    code="$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8080/v1/admin/domains/routes \
        -H "authorization: Bearer $admin_token" -H 'content-type: application/json' \
        -d "{\"hostname\": \"$files_host\", \"kind\": \"upstream\", \"upstreams\": [\"http://127.0.0.1:3900\"], \"note\": \"Garage: the projects' files\"}" || true)"
    case "$code" in
        201) echo "gateway route for $files_host made (point its DNS at this server)" ;;
        409) echo "gateway route for $files_host already there" ;;
        *) echo "couldn't make the gateway route for $files_host (HTTP $code)" ;;
    esac
    make_admin
else
    echo "floord isn't installed yet: run again with FLOORD_BIN=… (then it starts)"
fi

say "Backups"
backups_failed=
if [ -n "$backups_bucket" ] && [ -x /usr/local/bin/floord ]; then
    # Last, so whatever happens here, Floor is installed and running.
    BACKUP_S3_KEY_ID="$backups_key_id" BACKUP_S3_KEY_SECRET="$backups_key_secret" \
        BACKUP_RECOVERY_PASSWORD="$backups_password" \
        /usr/local/sbin/floor-backups auto --bucket "$backups_bucket" --region "$backups_region" </dev/null ||
        backups_failed=1
fi
if grep -qs '^repo1-type=s3' /etc/pgbackrest/pgbackrest.conf; then
    echo "Postgres is backed up to S3 (sudo floor-backups status)"
else
    echo "Postgres is backed up to THIS server's disk only: losing it would lose the data and the backups."
    echo "Keep them in S3: sudo floor-backups s3 --bucket NAME --region REGION, or the FLOOR_BACKUPS_ secrets in GitHub (docs/backups.md)"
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

# Failing makes it seen, and has the next deploy try again.
[ -z "$backups_failed" ] || die "Floor is installed and running, but its backups aren't as they should be: see Backups above"
