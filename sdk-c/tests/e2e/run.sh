#!/usr/bin/env bash
# End-to-end test of the C SDK against a running Floor.
#
#   FLOOR_OPERATOR_TOKEN=flp_... FLOOR_PROJECT=<slug> sdk-c/tests/e2e/run.sh <build>/floor_e2e
#
# FLOOR_URL is where the script calls Floor (http://127.0.0.1:8080). To have the device use another
# address, the project's own, set FLOOR_DEVICE_URL (https://<project>.localhost:8443), with
# SSL_CERT_FILE naming its certificate when that's self-signed.
#
# The token needs write access to the project's devices. The script:
#   1. publishes a small device type, sdk-e2e, so Floor stores the device's telemetry;
#   2. makes an auto-approve claim code;
#   3. runs the device (claim, token, MQTT, telemetry, health, then readings kept offline and
#      sent in a batch after reconnecting);
#   4. changes its settings and sends it a command;
#   5. checks Floor saw the command answered, the settings reported and the telemetry stored;
#   6. revokes and deletes the test device.
set -euo pipefail

URL=${FLOOR_URL:-http://127.0.0.1:8080}
DEVICE_URL=${FLOOR_DEVICE_URL:-$URL}
P=${FLOOR_PROJECT:?set FLOOR_PROJECT}
TOKEN=${FLOOR_OPERATOR_TOKEN:?set FLOOR_OPERATOR_TOKEN}
BIN=${1:?give the floor_e2e binary}
HW="SDK-C-E2E-$(date +%s)-$RANDOM"
WORK=$(mktemp -d)
PID=

api() { curl -fsS -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' "$@"; }
step() { printf '\n== %s\n' "$*"; }

cleanup() {
  [ -n "$PID" ] && kill "$PID" 2>/dev/null || true
  local id
  id=$(api "$URL/v1/projects/$P/devices" 2>/dev/null | jq -r --arg hw "$HW" '.[] | select(.hardware_id == $hw) | .id' || true)
  if [ -n "$id" ]; then
    api -X POST "$URL/v1/projects/$P/devices/$id/revoke" -d '{}' >/dev/null || true
    api -X DELETE "$URL/v1/projects/$P/devices/$id" >/dev/null || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

step "device type sdk-e2e"
if ! api "$URL/v1/projects/$P/device-types/sdk-e2e" >/dev/null 2>&1; then
  source=$'name = "SDK end-to-end test"\nversion = 1\n\n[telemetry.temp_c]\nunit = "°C"\ntype = "float"\n\n[telemetry.lamps_on]\ntype = "int"\n'
  api -X PUT "$URL/v1/projects/$P/device-types/sdk-e2e" -d "$(jq -n --arg s "$source" '{source: $s}')" >/dev/null
  echo "published"
else
  echo "already there"
fi

step "claim code"
CODE=$(api -X POST "$URL/v1/projects/$P/claim-codes" \
  -d '{"count": 1, "label": "C SDK end-to-end test", "auto_approve": true, "expires_in_days": 1}' |
  jq -r '.codes[0]')
echo "made one (auto-approve)"

step "device $P/$HW"
FLOOR_URL=$DEVICE_URL FLOOR_PROJECT=$P FLOOR_HARDWARE_ID=$HW FLOOR_CLAIM_CODE=$CODE \
  FLOOR_KEY="$WORK/device.key" FLOOR_KIND=sdk-e2e FLOOR_WAIT_SECONDS=30 \
  "$BIN" >"$WORK/device.log" 2>&1 &
PID=$!
for _ in $(seq 60); do
  grep -q "e2e: ready" "$WORK/device.log" && break
  if ! kill -0 "$PID" 2>/dev/null; then cat "$WORK/device.log"; echo "the device stopped"; exit 1; fi
  sleep 0.5
done
grep -q "e2e: ready" "$WORK/device.log" || { cat "$WORK/device.log"; echo "the device never got ready"; exit 1; }

step "settings and a command"
api -X PATCH "$URL/v1/projects/$P/devices/$HW/config" -d '{"set": {"telemetry_interval_s": 30}}' >/dev/null
CMD=$(api -X POST "$URL/v1/projects/$P/devices/$HW/commands" \
  -d '{"name": "relay.set", "args": {"switch": 3, "on": true}, "timeout_secs": 20}' | jq -r .id)
echo "command $CMD sent"
status=0
wait "$PID" || status=$?
PID=
cat "$WORK/device.log"
[ "$status" -eq 0 ] || { echo "the device failed"; exit 1; }

step "what Floor saw"
cmd=$(api "$URL/v1/projects/$P/devices/$HW/commands" | jq -c --arg id "$CMD" '.[] | select(.id == $id)')
echo "command: $cmd"
[ "$(jq -r .status <<<"$cmd")" = acked ] || { echo "the command wasn't acked"; exit 1; }
[ "$(jq -r .result.switch <<<"$cmd")" = 3 ] || { echo "the result is wrong"; exit 1; }

config=$(api "$URL/v1/projects/$P/devices/$HW/config")
echo "config: $(jq -c . <<<"$config")"
[ "$(jq -r '.reported.telemetry_interval_s // .reported.config.telemetry_interval_s' <<<"$config")" = 30 ] ||
  { echo "the settings weren't reported"; exit 1; }

points=0
for _ in $(seq 20); do
  points=$(api -X POST "$URL/v1/projects/$P/telemetry/query" \
    -d "$(jq -n --arg hw "$HW" '{field: "temp_c", agg: "count", devices: [$hw], range: "1h"}')" |
    jq '[.groups[].points[]? | .[1] // .value // 0] | add // 0')
  # 2 live, 3 kept offline and sent from the outbox, then 1 more through the outbox.
  [ "$points" != null ] && [ "${points%.*}" -ge 6 ] && break
  sleep 0.5
done
echo "telemetry: temp_c count $points"
[ "$points" != null ] && [ "${points%.*}" -eq 6 ] || { echo "Floor should have stored 6 readings, each once (4 sent from the outbox)"; exit 1; }

printf '\nC SDK end-to-end: ok\n'
