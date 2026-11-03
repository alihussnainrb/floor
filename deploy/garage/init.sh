#!/usr/bin/env sh
# One-time dev setup: give the single Garage node a storage role, then create the
# `floor-dev` bucket and an access key for it. Safe to re-run.
set -eu
# Git Bash on Windows would rewrite "/garage" into a Windows path.
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/.."
garage() { docker compose -f compose.yml exec -T garage /garage "$@"; }

node_id=$(garage status 2>/dev/null | awk '/^[0-9a-f]{16}/ {print $1; exit}')
if [ -z "$node_id" ]; then
  echo "garage is not running: docker compose -f deploy/compose.yml up -d garage" >&2
  exit 1
fi

if garage layout show 2>/dev/null | grep -q "No nodes currently have a role"; then
  garage layout assign -z dev -c 10G "$node_id"
  garage layout apply --version 1
fi

garage bucket info floor-dev >/dev/null 2>&1 || garage bucket create floor-dev
garage key info floor-dev >/dev/null 2>&1 || garage key create floor-dev
garage bucket allow --read --write --owner floor-dev --key floor-dev

echo
echo "S3 endpoint: http://127.0.0.1:3900 (region: garage, bucket: floor-dev)"
garage key info floor-dev --show-secret | grep -iE "key id|secret key"
