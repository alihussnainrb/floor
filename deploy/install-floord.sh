#!/bin/sh
# Installs (or upgrades) Floor on a server: Debian 13 (trixie) or Ubuntu 24.04 (noble), amd64.
#
#   curl -fsSL https://raw.githubusercontent.com/alihussnainrb/floor/main/deploy/install-floord.sh \
#     | sudo FLOOR_HOST=floor.example.com bash
#
# It downloads floord's newest release (floord, the console, the docs site and the install
# files; .github/workflows/floord-release.yml) from GitHub, checks it against the release's
# SHA256SUMS, unpacks it in /var/lib/floor-releases and runs its deploy/server/install.sh with
# FLOORD_BIN, CONSOLE_DIR and DOCS_DIR set. Safe to run again: install.sh never overwrites
# secrets or data.
#
# Upgrade: the same command with FLOOR_UPGRADE=1. install.sh then replaces floord and the console
# only, restarts floord and checks it (putting the previous one back if it doesn't come up). If
# the release's deploy/server/ changed since the last install, the whole install runs instead,
# as floor-deploy does.
#
# Options (or the environment variable):
#   --version V     FLOORD_VERSION    e.g. 0.2.0; default the newest that isn't a prerelease
#   --upgrade       FLOOR_UPGRADE=1   upgrade an installed server
#   --from DIR                        install from a folder holding a release's files (the
#                                     tarball and SHA256SUMS) instead of downloading them
#   --dry-run                         download, check and unpack into a temporary folder, print
#                                     the install.sh command, and stop (no root needed)
#                   FLOOR_URL         download from this Floor's packages
#                                     (/packages/binaries/floord/) instead of GitHub
#                   FLOOR_REPO        the GitHub repository, default alihussnainrb/floor
#                   FLOOR_RELEASES_DIR  where releases are unpacked (the last 5 kept),
#                                     default /var/lib/floor-releases, as floor-deploy's
# install.sh reads the rest from the environment: FLOOR_HOST (needed the first time),
# FLOOR_FILES_HOST, PUBLIC_IP, FLOOR_WHATSAPP. With sudo, set them after `sudo`, as above.
set -eu

repo="${FLOOR_REPO:-alihussnainrb/floor}"
floor_url="${FLOOR_URL:-}"
floor_url="${floor_url%/}"
version="${FLOORD_VERSION:-}"
upgrade="${FLOOR_UPGRADE:-}"
releases="${FLOOR_RELEASES_DIR:-/var/lib/floor-releases}"
target=x86_64-unknown-linux-gnu
from=""
dry_run=0

say() { printf 'install-floord: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="${2:?--version needs a value}"; shift 2 ;;
    --version=*) version="${1#*=}"; shift ;;
    --upgrade) upgrade=1; shift ;;
    --from) from="${2:?--from needs a folder}"; shift 2 ;;
    --from=*) from="${1#*=}"; shift ;;
    --dry-run) dry_run=1; shift ;;
    -h | --help) sed -n '2,/^set -eu/p' "$0" 2>/dev/null | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
done
version="${version#floord-}"
version="${version#v}"
[ "$upgrade" = 1 ] || upgrade=""

# This machine, before anything is downloaded (install.sh checks the same).
[ "$(uname -s)" = Linux ] || die "Floor's server runs on Linux (Debian 13 or Ubuntu 24.04)"
case "$(uname -m)" in
  x86_64 | amd64) ;;
  *) die "there's no floord release for $(uname -m) yet; build it from source (site/docs/ship/self-host.md)" ;;
esac
if [ "$dry_run" = 0 ]; then
  [ "$(id -u)" -eq 0 ] || die "run as root: curl … | sudo bash"
  # shellcheck disable=SC1091
  . /etc/os-release
  case "${ID:-}:${VERSION_CODENAME:-}" in
    debian:trixie | ubuntu:noble) ;;
    *) die "needs Debian 13 (trixie) or Ubuntu 24.04 (noble); this is ${PRETTY_NAME:-unknown}" ;;
  esac
  if [ -n "$upgrade" ]; then
    [ -f /etc/floor/floord.toml ] || die "Floor isn't installed here yet: run without FLOOR_UPGRADE first"
  elif [ -z "${FLOOR_HOST:-}" ] && [ ! -f /etc/floor/floord.toml ]; then
    die "set FLOOR_HOST, floord's public hostname: curl … | sudo FLOOR_HOST=floor.example.com bash"
  fi
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

# ------------------------------------------------------------------------- the release's files
if [ -n "$from" ]; then
  [ -f "$from/SHA256SUMS" ] || die "$from has no SHA256SUMS"
  if [ -n "$version" ]; then
    archive="floord-$version-$target.tar.gz"
  else
    archive=""
    for f in "$from"/floord-*-"$target".tar.gz; do [ -f "$f" ] && archive="${f##*/}"; done
    [ -n "$archive" ] || die "$from has no floord release for $target"
    version="${archive#floord-}"
    version="${version%-"$target".tar.gz}"
  fi
  [ -f "$from/$archive" ] || die "$from has no $archive"
  cp "$from/$archive" "$from/SHA256SUMS" "$tmp/"
  say "installing floord $version from $from"
else
  command -v curl >/dev/null 2>&1 || die "needs curl (apt-get install curl)"
  # HTTPS only, except a Floor on plain HTTP that FLOOR_URL names (a dev floord).
  case "$floor_url" in http://*) proto='=http,https' ;; *) proto='=https' ;; esac
  get() { curl -fsSL --proto "$proto" --proto-redir "$proto" --retry 3 "$@"; }
  if [ -n "$floor_url" ]; then
    base="$floor_url/packages/binaries/floord"
    if [ -z "$version" ]; then
      version=$(get "$base/latest") || die "can't reach $floor_url, or it has no floord release"
      version=$(printf '%s' "$version" | tr -d '[:space:]')
    fi
    base="$base/$version"
    where="$floor_url"
  else
    if [ -z "$version" ]; then
      # floord's releases are tagged floord-v<version>; the newest without a dash (a dash is a
      # prerelease). GitHub's "latest" release is the floor CLI's, so it's found by tag.
      tags=$(get "https://api.github.com/repos/$repo/releases?per_page=100") ||
        die "can't list $repo's releases on GitHub"
      version=$(printf '%s\n' "$tags" |
        sed -n 's/.*"tag_name": *"floord-v\([0-9][0-9A-Za-z.]*\)".*/\1/p' | sort -V | tail -n 1)
      [ -n "$version" ] || die "$repo has no floord release yet"
    fi
    base="https://github.com/$repo/releases/download/floord-v$version"
    where="github.com/$repo"
  fi
  archive="floord-$version-$target.tar.gz"
  say "downloading floord $version from $where"
  get -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || die "$where has no floord $version"
  get -o "$tmp/$archive" "$base/$archive" || die "floord $version has no $archive"
fi

# Check the tarball against the release's sums.
want=$(awk -v f="$archive" '{ n = $2; sub(/^\*/, "", n) } n == f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS doesn't list $archive"
got=$(sha256sum "$tmp/$archive" | cut -d' ' -f1)
[ "$want" = "$got" ] || die "$archive doesn't match SHA256SUMS (got $got, want $want)"
say "$archive matches SHA256SUMS"

# ------------------------------------------------------------------------------------ unpack
if [ "$dry_run" = 1 ]; then
  rel="$tmp/release"
else
  install -d -m 0750 "$releases"
  rel="$releases/$(date -u +%Y%m%dT%H%M%SZ)-floord-$version"
  [ ! -e "$rel" ] || rel="$rel-$$"
fi
mkdir "$rel"
tar -xzf "$tmp/$archive" -C "$rel" --no-same-owner
for f in floord console docs/docs.html deploy/server/install.sh deploy/server/floor-deploy; do
  [ -e "$rel/$f" ] || die "$archive has no $f"
done
chmod 0755 "$rel/floord" "$rel/deploy/server/install.sh" "$rel/deploy/server/floor-deploy"

# What the server is set up from: in an upgrade, when it changed, the whole install runs again
# (floor-deploy keeps the same sum).
files_sum=$(cd "$rel/deploy/server" && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-64)
last_sum=$(cat "$releases/server-files.sha256" 2>/dev/null || true)
if [ -n "$upgrade" ] && [ "$files_sum" != "$last_sum" ]; then
  say "the install files changed since the last install: installing the whole server"
  upgrade=""
fi

set -- env -u FLOOR_UPGRADE FLOORD_BIN="$rel/floord" CONSOLE_DIR="$rel/console" DOCS_DIR="$rel/docs"
[ -z "$upgrade" ] || set -- "$@" FLOOR_UPGRADE=1
set -- "$@" bash "$rel/deploy/server/install.sh"

if [ "$dry_run" = 1 ]; then
  say "dry run: floord $version is unpacked in $rel (removed on exit); as root this runs:"
  [ -z "${FLOOR_HOST:-}" ] || printf 'FLOOR_HOST=%s ' "$FLOOR_HOST"
  printf '%s\n' "$*"
  exit 0
fi

say "installing floord $version${upgrade:+ (upgrade)}"
"$@"
echo "$files_sum" > "$releases/server-files.sha256"
cp "$rel/REVISION" "$releases/current" 2>/dev/null || true

# Keep the last 5 (with floor-deploy's), by name: each starts with when it was installed (tar
# sets a folder's time to the release's).
for d in "$releases"/*/; do [ -d "$d" ] && printf '%s\n' "$d"; done | sort -r | tail -n +6 |
  while IFS= read -r d; do rm -rf "$d"; done
say "installed floord $version"
