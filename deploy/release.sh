#!/usr/bin/env bash
# The versions of Floor's packages, for .github/workflows/release.yml and the *-release.yml
# workflows it starts (docs/packages.md, "Releasing").
#
#   deploy/release.sh plan                # what this commit should release, a line each:
#                                         #   <package> beta|stable <tag>
#   deploy/release.sh stable <package>    # the tag of the package's stable version, if it's new
#   deploy/release.sh version <tag>       # check the tag against the files and print its version;
#                                         # for a beta, write its version into the files first
#
# A package's version is the one in its files. While that has no tag yet, merges make betas of it
# (0.8.0-beta.1, 0.8.0-beta.2, ...) and it waits for approval as stable. Once it's out, betas are
# of the next patch (0.8.1-beta.1), until the files say another version.
#
# `version` runs on every release runner, macOS and Windows too: bash 3.2, perl, no GNU options.
set -euo pipefail
cd "$(dirname "$0")/.."

# In the order they're released: `floor new --ts` asks for @usefloor/functions.
packages="functions sdk cli device-sdk floord"

die() { echo "::error::$*" >&2; exit 1; }

# The version in a package's files.
in_files() {
  case "$1" in
    functions) perl -ne 'print("$1\n"), exit if /^  "version": "(.*?)"/' sdk-functions/package.json ;;
    sdk) perl -ne 'print("$1\n"), exit if /^  "version": "(.*?)"/' sdk-ts/package.json ;;
    cli) perl -ne 'print("$1\n"), exit if /^version = "(.*?)"/' crates/floor/Cargo.toml ;;
    device-sdk) perl -ne 'print("$1\n"), exit if /^version = "(.*?)"/' sdk-device-rs/Cargo.toml ;;
    floord) perl -ne 'print("$1\n"), exit if /^version = "(.*?)"/' Cargo.toml ;;
    *) die "No package '$1' (there are: $packages)" ;;
  esac
}

# What a package is made from: a merge that changes none of it makes no beta.
paths() {
  case "$1" in
    functions) echo "sdk-functions" ;;
    sdk) echo "sdk-ts" ;;
    cli) echo "crates/floor crates/floor-macros" ;;
    device-sdk) echo "sdk-device-rs sdk-c sdk-arduino examples/devices/esp-idf" ;;
    floord) echo "crates console migrations deploy/server Cargo.toml Cargo.lock" ;;
  esac
}

tagged() { git rev-parse -q --verify "refs/tags/$1" >/dev/null; }

# The highest stable version with a tag; nothing if there's none.
last_stable() {
  git tag -l "$1-v*" | sed "s/^$1-v//" | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -1 || true
}

# Whether the files' version is to be released: newer than every stable one.
is_new() {
  local last
  last=$(last_stable "$1")
  [ "$2" != "$last" ] && [ "$(printf '%s\n%s\n' "$last" "$2" | sort -V | tail -1)" = "$2" ]
}

plan() {
  local p version last since base n
  for p in $packages; do
    version=$(in_files "$p")
    case "$version" in
      *-*) echo "$p is $version, a prerelease: release it by hand" >&2; continue ;;
    esac
    since=$(git describe --tags --abbrev=0 --match "$p-v*" 2>/dev/null || true)
    # shellcheck disable=SC2046
    if [ -n "$since" ] && git diff --quiet "$since" HEAD -- $(paths "$p") ':(exclude)*.md'; then
      echo "$p: nothing changed since $since" >&2
      continue
    fi
    if is_new "$p" "$version"; then
      base=$version
    else
      last=$(last_stable "$p")
      base="${last%.*}.$((${last##*.} + 1))"
    fi
    n=$(git tag -l "$p-v$base-beta.*" | sed 's/.*-beta\.//' | sort -n | tail -1)
    echo "$p beta $p-v$base-beta.$((${n:-0} + 1))"
    if [ "$base" = "$version" ]; then echo "$p stable $p-v$version"; fi
  done
}

stable() {
  local version
  version=$(in_files "$1")
  case "$version" in *-*) die "$1 is $version, a prerelease, not a stable version" ;; esac
  is_new "$1" "$version" ||
    die "$1 $version isn't new (the last is $(last_stable "$1")): raise the version in its files first"
  echo "$1-v$version"
}

# Write a version into a package's files, and into Cargo.lock.
write() {
  local p=$1 old=$2 names="" f
  export V=$3
  case "$p" in
    functions) perl -pi -e 's/^(  "version": ").*?"/$1$ENV{V}"/' sdk-functions/package.json ;;
    sdk) perl -pi -e 's/^(  "version": ").*?"/$1$ENV{V}"/' sdk-ts/package.json ;;
    cli)
      perl -pi -e 's/^(version = ").*?"/$1$ENV{V}"/' crates/floor/Cargo.toml crates/floor-macros/Cargo.toml
      perl -pi -e 's/^(floor(?:-macros)? = \{.*?version = ").*?"/$1$ENV{V}"/' Cargo.toml
      names="usefloor usefloor-macros"
      ;;
    device-sdk)
      perl -pi -e 's/^(version = ").*?"/$1$ENV{V}"/' sdk-device-rs/Cargo.toml
      perl -pi -e 's/^(version: ").*?"/$1$ENV{V}"/' sdk-c/idf_component.yml
      # CMake takes no prerelease part.
      perl -pi -e '($v = $ENV{V}) =~ s/-.*//; s/^(project\(floor_device VERSION )[0-9.]+/$1$v/' sdk-c/CMakeLists.txt
      perl -pi -e 's/^(#define FLOOR_SDK_VERSION ").*?"/$1$ENV{V}"/' sdk-c/include/floor/floor.h
      perl -pi -e 's/^(version=).*/$1$ENV{V}/' sdk-arduino/library.properties
      names="usefloor-device"
      ;;
    floord)
      perl -pi -e 's/^(version = ").*?"/$1$ENV{V}"/' Cargo.toml
      for f in crates/*/Cargo.toml; do
        if grep -q '^version.workspace = true' "$f"; then
          names="$names $(perl -ne 'print($1), exit if /^name = "(.*?)"/' "$f")"
        fi
      done
      ;;
  esac
  [ -z "$names" ] ||
    NAMES="$names" OLD="$old" perl -0pi -e '
      for my $n (split " ", $ENV{NAMES}) {
        s/(\[\[package\]\]\r?\nname = "\Q$n\E"\r?\nversion = ")\Q$ENV{OLD}\E"/$1$ENV{V}"/ or die "no $n $ENV{OLD} in Cargo.lock\n";
      }' Cargo.lock
}

version() {
  local tag=$1 p version files
  p="${tag%%-v[0-9]*}"
  version="${tag#"$p"-v}"
  [ "$p-v$version" = "$tag" ] || die "The tag must look like cli-v1.2.3, not '$tag'"
  files=$(in_files "$p")
  if [ "$version" != "$files" ]; then
    case "$version" in
      *-beta.*) write "$p" "$files" "$version" ;;
      *) die "$tag says $version, but $p is $files in its files" ;;
    esac
  fi
  echo "$version"
}

case "${1:-}" in
  plan) plan ;;
  stable) stable "${2:?which package}" ;;
  version) version "${2:?which tag}" ;;
  *) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2 ;;
esac
