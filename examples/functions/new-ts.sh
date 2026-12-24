#!/usr/bin/env bash
# What `floor new --ts` makes installs, type-checks, builds and passes its test, with one of
# everything `floor new` adds, and with @usefloor/functions packed as npm would have it.
#
#   examples/functions/new-ts.sh [the floor CLI]
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
floor=$(realpath "${1:-$root/target/debug/floor}")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

(cd "$root/sdk-functions" && bun run build && bun pm pack --destination "$work" >/dev/null)
cd "$work"
"$floor" new shop --ts
cd shop
jq --arg at "file:$(ls "$work"/*.tgz)" '.dependencies["@usefloor/functions"] = $at' package.json >p
mv p package.json
bun install

"$floor" new route 'orders/[id]' --can orders:read
"$floor" new route 'orders/[id]' --method patch --role 'admin, clerk'
"$floor" new route orders/ --method post
"$floor" new route 'files/[...path]' --public
"$floor" new job nightly --cron '0 2 * * *'
"$floor" new job mail --queue mail
"$floor" new mqtt events
bun run typecheck
bun run test
jq -e '(.routes | length) == 5 and (.events | length) == 3' .floor/manifest.json >/dev/null
