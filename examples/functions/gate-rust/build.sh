#!/bin/sh
# What `floor deploy` does with this crate, without Floor: the release binary and the manifest it
# writes of itself, in .floor. For the tests in crates/functions/tests/real.rs.
set -eu
cd "$(dirname "$0")"
cargo build --release --locked
bin=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/release/gate-rust
rm -rf .floor && mkdir -p .floor/bin
"$bin" --functions-manifest .floor/bin/gate-rust > .floor/manifest.json
cp "$bin" .floor/bin/
