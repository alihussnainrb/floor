#!/usr/bin/env sh
# One-time dev setup: give the single Garage node a storage role, then create the
# `floor-dev` bucket and import floord's fixed dev key for it. Safe to re-run.
# DEV ONLY: the key below is public (it is also in deploy/floord.dev.toml).
set -eu
# Git Bash on Windows would rewrite "/garage" into a Windows path.
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/.."
garage() { docker compose -f compose.yml exec -T garage /garage "$@"; }

KEY_ID=GKf1007de7f1007de7f1007de7
KEY_SECRET=f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7f1007de7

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
garage key info "$KEY_ID" >/dev/null 2>&1 || garage key import --yes -n floord-dev "$KEY_ID" "$KEY_SECRET"
garage bucket allow --read --write --owner floor-dev --key "$KEY_ID"

echo
echo "S3 endpoint: http://127.0.0.1:3900 (region: garage, bucket: floor-dev, key: $KEY_ID)"
