#!/usr/bin/env sh
# Restore drill: rebuild the Floor Postgres server from its pgBackRest repository in a throwaway
# container, check the restored data against the live server, and report the result to Floor.
# It never touches the live data volume, and the restored server doesn't archive WAL, so the
# repository is left exactly as it was.
#
#   sh deploy/backup/restore-drill.sh                          # latest point (end of WAL)
#   sh deploy/backup/restore-drill.sh "2026-11-12 09:30:00+05"  # point-in-time
#
# Production: run it quarterly on a scratch VM with the same image and the R2 repository
# settings (see docs/backups.md), with FLOOR_REPO_VOLUME unset and the PGBACKREST_REPO1_*
# secrets in the environment.
set -eu
# Git Bash on Windows would rewrite container paths into Windows paths.
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/.."

TARGET="${1:-}"
IMAGE="${FLOOR_PG_IMAGE:-timescale/timescaledb-ha:pg17}"
REPO_VOLUME="${FLOOR_REPO_VOLUME-floor_pgbackrest-repo}"
LIVE="docker compose -f compose.yml exec -T postgres psql -U floor -d floor -Atc"

# What the restored server must contain (taken from the live server now, so a point-in-time
# drill should compare against data that existed at its target).
expected_projects=$($LIVE "SELECT string_agg(slug, ',' ORDER BY slug) FROM core.projects")
expected_dbs=$($LIVE "SELECT string_agg(datname, ',' ORDER BY datname) FROM pg_database WHERE NOT datistemplate")

if [ -n "$TARGET" ]; then
  restore_args="--type=time --target=\"$TARGET\" --target-action=promote"
else
  restore_args=""
fi

# Docker arguments as positional parameters, so paths with spaces survive.
conf="$(pwd -W 2>/dev/null || pwd)/pgbackrest/pgbackrest.conf"
set -- -v "$conf:/etc/floor/pgbackrest.conf:ro"
if [ -n "$REPO_VOLUME" ]; then
  set -- "$@" -v "$REPO_VOLUME:/home/postgres/pgbackrest-repo:ro"
fi

started=$(date +%s)
set +e
output=$(docker run --rm "$@" \
  -e PGBACKREST_CONFIG=/etc/floor/pgbackrest.conf -e PGBACKREST_STANZA=floor \
  -e PGBACKREST_REPO1_S3_KEY -e PGBACKREST_REPO1_S3_KEY_SECRET -e PGBACKREST_REPO1_CIPHER_PASS \
  --entrypoint bash "$IMAGE" -c "
set -eu
data=/home/postgres/drill/data
bin=/usr/lib/postgresql/17/bin
pgbackrest restore --pg1-path=\$data --log-level-console=warn $restore_args
# No archiving from the copy, and its own socket and port.
\$bin/pg_ctl -D \$data -w -t 900 -l /tmp/pg.log \
  -o \"-c archive_mode=off -c port=5433 -c unix_socket_directories=/tmp -c listen_addresses=''\" start >/dev/null
q() { psql -h /tmp -p 5433 -U floor -d floor -Atc \"\$1\"; }
for _ in \$(seq 900); do [ \"\$(q 'SELECT pg_is_in_recovery()')\" = f ] && break; sleep 1; done
[ \"\$(q 'SELECT pg_is_in_recovery()')\" = f ] || { echo 'still in recovery'; tail -20 /tmp/pg.log; exit 1; }
echo \"backup=\$(pgbackrest info --output=json | grep -o '\"label\":\"[^\"]*\"' | tail -1 | cut -d'\"' -f4)\"
echo \"projects=\$(q \"SELECT string_agg(slug, ',' ORDER BY slug) FROM core.projects\")\"
echo \"databases=\$(q \"SELECT string_agg(datname, ',' ORDER BY datname) FROM pg_database WHERE NOT datistemplate\")\"
echo \"restored_to=\$(q 'SELECT now()')\"
\$bin/pg_ctl -D \$data -m fast stop >/dev/null
" 2>&1)
status=$?
set -e
finished=$(date +%s)
duration=$((finished - started))

value() { printf '%s\n' "$output" | sed -n "s/^$1=//p" | tail -1; }
backup=$(value backup)
projects=$(value projects)
databases=$(value databases)

ok=true
notes="restored projects [$projects], databases [$databases]"
if [ $status -ne 0 ]; then
  ok=false
  notes="restore failed: $(printf '%s' "$output" | tail -5 | tr '\n' ' ')"
elif [ -z "$TARGET" ] && [ "$projects" != "$expected_projects" ]; then
  ok=false
  notes="projects differ: restored [$projects], live [$expected_projects]"
elif [ -z "$TARGET" ] && [ "$databases" != "$expected_dbs" ]; then
  ok=false
  notes="databases differ: restored [$databases], live [$expected_dbs]"
fi

echo "Drill $( [ $ok = true ] && echo PASSED || echo FAILED ) in ${duration}s from backup ${backup:-?}"
echo "  $notes"

# Report to Floor when the CLI is signed in (FLOOR_ENDPOINT / FLOOR_TOKEN or `floor login`).
FLOOR="${FLOOR_CLI:-floor}"
if command -v "$FLOOR" >/dev/null 2>&1 || [ -x "$FLOOR" ]; then
  "$FLOOR" backups drill-report --ok "$ok" --duration "$duration" --backup "${backup:-}" \
    --target "${TARGET:-latest}" --notes "$notes" || echo "  (couldn't report the drill to Floor)"
fi
[ $ok = true ]
