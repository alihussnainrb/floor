#!/usr/bin/env bash
# Copy Floor's C SDK into src/, so the library builds on its own (the Arduino IDE compiles only
# what's under src/). Run it before building from this repository, and before packaging:
#
#   sdk-arduino/tools/vendor.sh              # copies into sdk-arduino/src
#   sdk-arduino/tools/vendor.sh --zip out/   # and makes FloorDevice-<version>.zip there
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
sdk="$here/../sdk-c"
src="$here/src"
rm -rf "$src/floor" "$src/floor_c"
mkdir -p "$src/floor" "$src/floor_c"
cp "$sdk"/include/floor/*.h "$src/floor/"
cp "$sdk"/src/*.c "$src/floor_c/"
cp "$sdk"/ports/mbedtls/floor_mbedtls.[ch] "$src/"
cp "$sdk"/ports/esp-idf/floor_esp.[ch] "$src/"
echo "vendored Floor's C SDK into $src"
if [ "${1:-}" = "--zip" ]; then
  out=$(cd "${2:?give a folder for the zip}" && pwd)
  version=$(sed -n 's/^version=//p' "$here/library.properties")
  stage=$(mktemp -d)
  cp -r "$here" "$stage/FloorDevice"
  rm -rf "$stage/FloorDevice/tools" "$stage/FloorDevice/.gitignore"
  (cd "$stage" && zip -qr "$out/FloorDevice-$version.zip" FloorDevice)
  rm -rf "$stage"
  echo "made $out/FloorDevice-$version.zip"
fi
