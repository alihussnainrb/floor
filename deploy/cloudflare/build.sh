#!/usr/bin/env bash
# Puts together what Cloudflare serves, in deploy/cloudflare/dist: the built site (landing page
# and docs) and the built console, each with its _headers and _redirects (docs/cloudflare.md).
#
#   deploy/cloudflare/build.sh [the site's export] [the built console]
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
site="${1:-$root/site/app/out}"
console="${2:-$root/console/dist}"
here="$root/deploy/cloudflare"

for page in "$site/index.html" "$site/docs/pages.json" "$console/index.html"; do
    [ -f "$page" ] || { echo "$page isn't there: build the site and the console first" >&2; exit 1; }
done
rm -rf "$here/dist"
mkdir "$here/dist"
cp -R "$site" "$here/dist/site"
cp -R "$console" "$here/dist/console"
cp "$here/site/_headers" "$here/site/_redirects" "$here/dist/site/"
cp "$here/console/_headers" "$here/dist/console/"
