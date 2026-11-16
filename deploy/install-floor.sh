#!/bin/sh
# Installs (or upgrades) the floor CLI from Floor's GitHub releases, for Linux (x86_64, aarch64;
# glibc 2.35+) and macOS (Apple silicon). Windows: deploy/install-floor.ps1.
#
#   sh install-floor.sh                    # the latest release
#   sh install-floor.sh --version 0.2.0    # that one (also to go back to it)
#   gh api repos/inlights3/floor/contents/deploy/install-floor.sh \
#     -H 'Accept: application/vnd.github.raw' | sh -s -- --version 0.2.0
#
# The repo is private, so it signs in to GitHub with $GH_TOKEN, $GITHUB_TOKEN or `gh auth token`
# (any token that can read the repo's contents). It checks the download against the release's
# SHA256SUMS and puts `floor` in ~/.local/bin, adding that to your shell's PATH if it isn't.
#
# Options (or the environment variable):
#   --version V        FLOOR_VERSION      e.g. 0.2.0 or cli-v0.2.0; default the newest release
#   --dir DIR          FLOOR_INSTALL_DIR  default ~/.local/bin
#   --repo OWNER/NAME  FLOOR_REPO         default inlights3/floor
#   --from DIR                            install from a folder holding a release's files
#                                         (the archive and SHA256SUMS) instead of GitHub
#   --no-modify-path   FLOOR_NO_MODIFY_PATH (any value): leave shell profiles alone
set -eu

repo="${FLOOR_REPO:-inlights3/floor}"
version="${FLOOR_VERSION:-}"
dir="${FLOOR_INSTALL_DIR:-${HOME:?}/.local/bin}"
api="${FLOOR_GITHUB_API:-https://api.github.com}"
from=""
modify_path=1
[ -z "${FLOOR_NO_MODIFY_PATH:-}" ] || modify_path=0

say() { printf 'floor-install: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="${2:?--version needs a value}"; shift 2 ;;
    --version=*) version="${1#*=}"; shift ;;
    --dir) dir="${2:?--dir needs a value}"; shift 2 ;;
    --dir=*) dir="${1#*=}"; shift ;;
    --repo) repo="${2:?--repo needs a value}"; shift 2 ;;
    --repo=*) repo="${1#*=}"; shift ;;
    --from) from="${2:?--from needs a folder}"; shift 2 ;;
    --from=*) from="${1#*=}"; shift ;;
    --no-modify-path) modify_path=0; shift ;;
    -h | --help) sed -n '2,/^set -eu/p' "$0" 2>/dev/null | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option: $1 (try --help)" ;;
  esac
done
version="${version#cli-}"
version="${version#v}"

# Which build this machine runs.
os=$(uname -s)
arch=$(uname -m)
case "$os" in
  Linux)
    case "$arch" in
      x86_64 | amd64) target=x86_64-unknown-linux-gnu ;;
      aarch64 | arm64) target=aarch64-unknown-linux-gnu ;;
      *) die "no floor build for Linux on $arch; build it with cargo (README)" ;;
    esac
    if ldd --version 2>&1 | grep -qi musl; then
      die "this Linux uses musl; the floor builds need glibc 2.35+. Build it with cargo (README)"
    fi
    ;;
  Darwin)
    # A shell under Rosetta says x86_64 on Apple silicon.
    if [ "$arch" = arm64 ] || [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then
      target=aarch64-apple-darwin
    else
      die "no floor build for Intel Macs; build it with cargo (README)"
    fi
    ;;
  MINGW* | MSYS* | CYGWIN*) die "on Windows, use deploy/install-floor.ps1" ;;
  *) die "no floor build for $os" ;;
esac

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  else openssl dgst -sha256 -r "$1" | cut -d' ' -f1
  fi
}

tmp=$(mktemp -d 2>/dev/null || mktemp -d -t floor-install)
trap 'rm -rf "$tmp"' EXIT INT TERM

if [ -n "$from" ]; then
  [ -f "$from/SHA256SUMS" ] || die "$from has no SHA256SUMS"
  if [ -n "$version" ]; then
    archive="floor-$version-$target.tar.gz"
  else
    archive=""
    for f in "$from"/floor-*-"$target".tar.gz; do [ -f "$f" ] && archive="${f##*/}"; done
    [ -n "$archive" ] || die "$from has no floor archive for $target"
    version="${archive#floor-}"
    version="${version%-"$target".tar.gz}"
  fi
  [ -f "$from/$archive" ] || die "$from has no $archive"
  cp "$from/$archive" "$from/SHA256SUMS" "$tmp/"
  say "installing floor $version ($target) from $from"
else
  command -v curl >/dev/null 2>&1 || die "needs curl"
  token="${GH_TOKEN:-${GITHUB_TOKEN:-}}"
  if [ -z "$token" ] && command -v gh >/dev/null 2>&1; then
    token=$(gh auth token 2>/dev/null || true)
  fi
  [ -n "$token" ] || say "no GitHub token (GH_TOKEN, GITHUB_TOKEN or gh auth login); trying without one"

  # HTTPS only (plain HTTP only when FLOOR_GITHUB_API points at one, for testing).
  case "$api" in http://*) proto='=http,https' ;; *) proto='=https' ;; esac

  # curl with GitHub's headers. The token goes in through stdin, so it never shows in `ps`.
  # curl doesn't send it on to the host a download redirects to.
  gh_curl() {
    accept="$1"; shift
    {
      [ -z "$token" ] || printf 'header = "Authorization: Bearer %s"\n' "$token"
      printf 'header = "Accept: %s"\n' "$accept"
      printf 'header = "X-GitHub-Api-Version: 2022-11-28"\n'
    } | curl -fsSL --proto "$proto" --proto-redir "$proto" --retry 3 -K - "$@"
  }
  api_get() { gh_curl application/vnd.github+json "$api/repos/$repo/$1"; }

  # The release's assets, one "name<TAB>API URL" per line. Asset objects list "url" (…/assets/N)
  # before "name", and nothing else in a release has an …/releases/assets/ URL.
  assets_of() {
    grep -oE '"(url|name)": *"[^"]*"' "$1" | awk '
      /"url":/ { u = $0; sub(/^"url": *"/, "", u); sub(/"$/, "", u)
                 asset = (u ~ /\/releases\/assets\/[0-9]+$/) ? u : ""; next }
      /"name":/ && asset != "" { n = $0; sub(/^"name": *"/, "", n); sub(/"$/, "", n)
                                 printf "%s\t%s\n", n, asset; asset = "" }'
  }

  # The newest first: cli-v* tags, without prereleases (a dash) unless one was asked for.
  if [ -n "$version" ]; then
    candidates="$version"
  else
    api_get git/matching-refs/tags/cli-v > "$tmp/refs.json" ||
      die "can't list $repo's tags (is the token allowed to read the repo?)"
    candidates=$(grep -oE '"ref": *"refs/tags/cli-v[0-9][^"]*"' "$tmp/refs.json" |
      sed 's/.*cli-v//; s/"$//' | grep -v -- - |
      sort -t. -k1,1nr -k2,2nr -k3,3nr | head -n 3) || true
    [ -n "$candidates" ] || die "$repo has no floor CLI releases yet"
  fi

  # A tag can be there before its release has finished building, so fall back to the one before.
  archive=""
  for v in $candidates; do
    if api_get "releases/tags/cli-v$v" > "$tmp/release.json" 2>/dev/null; then
      assets_of "$tmp/release.json" > "$tmp/assets"
      if grep -q "^floor-$v-$target.tar.gz	" "$tmp/assets" && grep -q '^SHA256SUMS	' "$tmp/assets"; then
        version="$v"; archive="floor-$v-$target.tar.gz"; break
      fi
    fi
    say "cli-v$v has no $target build yet"
  done
  [ -n "$archive" ] || die "no release of $repo has a floor build for $target"

  say "downloading floor $version ($target) from $repo"
  for f in "$archive" SHA256SUMS; do
    url=$(grep "^$f	" "$tmp/assets" | cut -f2)
    gh_curl application/octet-stream -o "$tmp/$f" "$url" || die "couldn't download $f"
  done
fi

# Check the archive against the release's sums.
want=$(awk -v f="$archive" '{ n = $2; sub(/^\*/, "", n) } n == f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS doesn't list $archive"
got=$(sha256 "$tmp/$archive")
[ "$want" = "$got" ] || die "$archive doesn't match SHA256SUMS (got $got, want $want)"

mkdir -p "$tmp/x"
tar -xzf "$tmp/$archive" -C "$tmp/x" floor || die "$archive has no floor in it"
mkdir -p "$dir"
# Into the folder first, then renamed over the old one: a running floor keeps working.
cp "$tmp/x/floor" "$dir/.floor.new"
chmod 755 "$dir/.floor.new"
mv -f "$dir/.floor.new" "$dir/floor"
say "installed $("$dir/floor" --version 2>/dev/null || echo "floor $version") to $dir/floor"

# On the PATH?
case ":$PATH:" in
  *":$dir:"*) exit 0 ;;
esac
if [ "$modify_path" = 0 ]; then
  say "$dir isn't on your PATH; add it to use floor by name"
  exit 0
fi
case "$dir" in
  "$HOME"/*) shown="\$HOME/${dir#"$HOME"/}" ;;
  *) shown="$dir" ;;
esac
case "${SHELL:-}" in
  */zsh) profile="${ZDOTDIR:-$HOME}/.zshrc"; line="export PATH=\"$shown:\$PATH\"" ;;
  */bash)
    if [ "$os" = Darwin ]; then profile="$HOME/.bash_profile"; else profile="$HOME/.bashrc"; fi
    line="export PATH=\"$shown:\$PATH\"" ;;
  */fish) profile="$HOME/.config/fish/conf.d/floor.fish"; line="fish_add_path \"$dir\"" ;;
  *) profile="$HOME/.profile"; line="export PATH=\"$shown:\$PATH\"" ;;
esac
if [ -f "$profile" ] && grep -qF "$line" "$profile"; then
  :
else
  mkdir -p "$(dirname "$profile")"
  printf '\n# floor CLI\n%s\n' "$line" >> "$profile"
  say "added $dir to the PATH in $profile"
fi
say "open a new shell (or run: $line) to use floor"
