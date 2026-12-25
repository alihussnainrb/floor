#!/usr/bin/env bash
# The device SDKs' release files (.github/workflows/device-sdk-release.yml), made in a folder:
#
#   deploy/package-device-sdks.sh dist           # the SDKs
#   deploy/package-device-sdks.sh dist c arduino # without the Rust crate (no cargo needed)
#   deploy/package-device-sdks.sh dist agent     # floor-agent, for this computer's processor
#
#   floor-device-c-<version>.zip        floor_device/: the C SDK, also an ESP-IDF component
#   floor-esp-idf-example-<version>.zip an ESP-IDF project with the SDK in components/
#   FloorDevice-<version>.zip           the Arduino library
#   usefloor-device-<version>.crate     the Rust SDK, as crates.io would get it
#   floor-agent-<version>-linux-<x86_64|aarch64>.tar.gz  the ready program for Linux devices
#
# FLOOR_ALLOW_DIRTY=1 takes a checkout with changes, as a beta's is (deploy/release.sh).
#
# They share one version, and this fails when the files that carry it disagree.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?give a folder for the files}"
out=$(cd "$1" && pwd)
shift
[ $# -gt 0 ] || set -- c arduino rust

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/sdk-device-rs/Cargo.toml" | head -1)
same() {
  if [ "$2" != "$version" ]; then
    echo "$1 says ${2:-nothing}, but sdk-device-rs/Cargo.toml is $version" >&2
    exit 1
  fi
}
same sdk-c/idf_component.yml "$(sed -n 's/^version: "\(.*\)"/\1/p' "$root/sdk-c/idf_component.yml")"
# CMake takes no prerelease part.
cmake=$(sed -n 's/^project(floor_device VERSION \([0-9.]*\).*/\1/p' "$root/sdk-c/CMakeLists.txt")
[ "$cmake" = "${version%%-*}" ] || same sdk-c/CMakeLists.txt "$cmake"
same sdk-arduino/library.properties "$(sed -n 's/^version=//p' "$root/sdk-arduino/library.properties")"

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
for part in "$@"; do
  case "$part" in
    c)
      cp -r "$root/sdk-c" "$stage/floor_device"
      rm -f "$out/floor-device-c-$version.zip" "$out/floor-esp-idf-example-$version.zip"
      (cd "$stage" && zip -qr "$out/floor-device-c-$version.zip" floor_device)
      # The example builds the SDK from this repository; on its own, from its components/ folder.
      example="$stage/floor-esp-idf-example"
      mkdir -p "$example/components"
      (cd "$root/examples/devices/esp-idf" && cp -r CMakeLists.txt sdkconfig.defaults main "$example/")
      cp "$root/LICENSE" "$example/"
      cp -r "$stage/floor_device" "$example/components/"
      sed -i '/^# It builds the SDK from/,+1d; /^set(EXTRA_COMPONENT_DIRS/d' "$example/CMakeLists.txt"
      sed -i 's/PRIV_REQUIRES sdk-c /PRIV_REQUIRES floor_device /' "$example/main/CMakeLists.txt"
      grep -q 'PRIV_REQUIRES floor_device ' "$example/main/CMakeLists.txt"
      ! grep -rq 'sdk-c' "$example/CMakeLists.txt" "$example/main"
      (cd "$stage" && zip -qr "$out/floor-esp-idf-example-$version.zip" floor-esp-idf-example)
      ;;
    arduino)
      rm -f "$out/FloorDevice-$version.zip"
      "$root/sdk-arduino/tools/vendor.sh" --zip "$out"
      ;;
    rust)
      (cd "$root" && cargo package --locked ${FLOOR_ALLOW_DIRTY:+--allow-dirty} -p usefloor-device --target-dir "$stage/target")
      cp "$stage/target/package/usefloor-device-$version.crate" "$out/"
      ;;
    agent)
      # With musl, all in one file: it runs whatever C library the device's Linux has. Needs
      # musl-tools and `rustup target add <arch>-unknown-linux-musl`.
      arch=$(uname -m)
      target="$arch-unknown-linux-musl"
      built="${CARGO_TARGET_DIR:-$root/target}/$target/release"
      (cd "$root" && env "CC_${target//-/_}=musl-gcc" cargo build --release --locked -p usefloor-device --features agent \
        --bin floor-agent --target "$target")
      [ "$("$built/floor-agent" --version)" = "floor-agent $version" ]
      tar -czf "$out/floor-agent-$version-linux-$arch.tar.gz" --owner=0 --group=0 -C "$built" floor-agent
      ;;
    *) echo "unknown part: $part (c, arduino, rust, agent)" >&2; exit 1 ;;
  esac
done
ls -l "$out"
