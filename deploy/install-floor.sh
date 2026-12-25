#!/bin/sh
# Floor's one installer: the floor CLI, for Linux (x86_64, aarch64; glibc 2.35+) and macOS
# (Apple silicon), and with --server a whole Floor server on this machine (`floor server
# install`). Windows: install.ps1. Floor's site serves this script at /install.sh (floord too):
#
#   curl -fsSL https://usefloor.dev/install.sh | sh
#   curl -fsSL https://usefloor.dev/install.sh | sh -s -- --version 0.2.0
#   curl -fsSL https://usefloor.dev/install.sh | sh -s -- --server     # then sets up a server
#
# It downloads the build for this machine from Floor's packages (/packages/binaries/floor/, no
# sign-in needed), checks it against the version's SHA256SUMS and puts `floor` in ~/.local/bin,
# adding that to your shell's PATH if it isn't.
#
# Options (or the environment variable):
#   --version V        FLOOR_VERSION         e.g. 0.2.0, or a beta such as 0.8.0-beta.1 (from
#                                            GitHub); default the newest that isn't a beta
#   --dir DIR          FLOOR_INSTALL_DIR     default ~/.local/bin
#   --from DIR                               install from a folder holding a version's files
#                                            (the archive and SHA256SUMS) instead of Floor
#   --no-modify-path   FLOOR_NO_MODIFY_PATH  (any value) leave shell profiles alone
#   --server [ARGS]                          then run `floor server install ARGS` (every
#                                            option after --server is its), which asks for
#                                            what the server needs and uses sudo
#                      FLOOR_URL             the Floor to download from
set -eu

url="${FLOOR_URL:-https://app.usefloor.dev}"
url="${url%/}"
version="${FLOOR_VERSION:-}"
dir="${FLOOR_INSTALL_DIR:-${HOME:?}/.local/bin}"
from=""
modify_path=1
server=0
[ -z "${FLOOR_NO_MODIFY_PATH:-}" ] || modify_path=0

say() { printf 'floor-install: %s\n' "$*" >&2; }
die() { say "$*"; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --version) version="${2:?--version needs a value}"; shift 2 ;;
    --version=*) version="${1#*=}"; shift ;;
    --dir) dir="${2:?--dir needs a value}"; shift 2 ;;
    --dir=*) dir="${1#*=}"; shift ;;
    --from) from="${2:?--from needs a folder}"; shift 2 ;;
    --from=*) from="${1#*=}"; shift ;;
    --no-modify-path) modify_path=0; shift ;;
    --server) server=1; shift; break ;;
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
  MINGW* | MSYS* | CYGWIN*) die "on Windows, use install.ps1: irm $url/install.ps1 | iex" ;;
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
  # HTTPS only, except a Floor on plain HTTP that FLOOR_URL names (a dev floord).
  case "$url" in http://*) proto='=http,https' ;; *) proto='=https' ;; esac
  get() { curl -fsSL --proto "$proto" --proto-redir "$proto" --retry 3 "$@"; }
  base="$url/packages/binaries/floor"
  if [ -z "$version" ]; then
    version=$(get "$base/latest") || die "can't reach $url, or it has no floor CLI yet"
    version=$(printf '%s' "$version" | tr -d '[:space:]')
  fi
  archive="floor-$version-$target.tar.gz"
  files="$base/$version"
  # Betas are only on GitHub.
  case "$version" in
    *-beta.*) url=https://github.com/alihussnainrb/floor; files="$url/releases/download/cli-v$version" ;;
  esac
  say "downloading floor $version ($target) from $url"
  get -o "$tmp/SHA256SUMS" "$files/SHA256SUMS" || die "$url has no floor $version"
  get -o "$tmp/$archive" "$files/$archive" || die "floor $version has no build for $target"
fi

# Check the archive against the version's sums.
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
add_to_path() {
  case ":$PATH:" in
    *":$dir:"*) return 0 ;;
  esac
  if [ "$modify_path" = 0 ]; then
    say "$dir isn't on your PATH; add it to use floor by name"
    return 0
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
}
add_to_path

# A server: floor sets it up, asking on the terminal (this script itself came in on standard input).
if [ "$server" = 1 ]; then
  if (: </dev/tty) 2>/dev/null; then
    exec "$dir/floor" server install "$@" </dev/tty
  fi
  exec "$dir/floor" server install "$@"
fi
