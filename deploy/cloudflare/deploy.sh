#!/usr/bin/env bash
# Puts Floor's pages on Cloudflare, after build.sh (docs/cloudflare.md). Needs CLOUDFLARE_API_TOKEN
# and CLOUDFLARE_ACCOUNT_ID, except with --dry-run, which only checks the files and settings.
#
#   deploy/cloudflare/deploy.sh [--dry-run]
set -euo pipefail
cd "$(dirname "$0")"

for worker in site www console; do
    npx --yes wrangler@4.177.0 deploy --config "$worker/wrangler.jsonc" "$@"
done
