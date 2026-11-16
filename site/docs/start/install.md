+++
title = "Install"
description = "Install the floor CLI, sign in, and set up Cargo and Postgres to build backends."
+++

At the end of this page you have the `floor` CLI signed in to Floor, Cargo able to fetch the `floor` crate from Floor's registry, and a local Postgres for `floor dev` and `floor test`. You need a Floor account and a terminal on Linux, macOS or Windows.

## 1. Install the CLI

On Linux and macOS:

```bash
curl -fsSL https://floor.inlights.ai/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://floor.inlights.ai/install.ps1 | iex
```

The installer needs no sign-in. It downloads the newest `floor` for your machine, checks it against the version's `SHA256SUMS`, puts it in `~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\floor`) and adds that folder to your PATH. Open a new terminal and check it:

```bash
floor --version
```

There are builds for Linux (x86_64 and aarch64, glibc 2.35 or newer), macOS on Apple silicon and Windows on x86_64. On anything else, build it with Cargo once step 4 is done:

```bash
cargo install floor --registry floor --features cli
```

To upgrade, run the install command again. For a given version: `curl -fsSL https://floor.inlights.ai/install.sh | sh -s -- --version 0.2.0`, or on Windows set `$env:FLOOR_VERSION = "0.2.0"` first.

## 2. Sign in

```bash
floor login --endpoint https://floor.inlights.ai --email you@inlights.ai
```

It asks for your password and saves the endpoint and a token in `floor/credentials.toml` under your config folder (`~/.config` on Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows). Later commands use them. Check who you are:

```bash
floor whoami
```

Sign in before `floor new`: it writes Floor's registry address into each new backend from the endpoint you signed in to.

## 3. Install Rust

Backends build with stable Rust. Install it with [rustup](https://rustup.rs) if you don't have it:

```bash
rustup toolchain install stable
```

Each backend `floor new` makes has a `rust-toolchain.toml` that picks `stable`.

## 4. Let Cargo read Floor's registry

The `floor` crate lives in Floor's own Cargo registry, which needs a token to read. Make an access token in the console under **Settings**, or with the CLI. A token for packages alone is the safest one to keep on a laptop:

```bash
floor tokens create "cargo on my laptop" --area packages
```

The secret is shown once. Give it to Cargo, once per machine:

```bash
cargo login --registry floor
```

Each backend's `.cargo/config.toml` (written by `floor new`) names the registry:

```toml
[registries.floor]
index = "sparse+https://floor.inlights.ai/packages/cargo/"
credential-provider = "cargo:token"
```

In CI, set `CARGO_REGISTRIES_FLOOR_TOKEN` instead of running `cargo login`.

## 5. Run a local Postgres

`floor dev` and `floor test` use a Postgres on your machine: `floor dev` keeps a `<backend>_dev` database there, and each test makes a database of its own and drops it after. By default they connect to `postgres://floor:floor@127.0.0.1:5432/postgres`. With Docker:

```bash
docker run -d --name floor-postgres -e POSTGRES_USER=floor -e POSTGRES_PASSWORD=floor -p 127.0.0.1:5432:5432 postgres:17
```

To use another server, point `FLOOR_DEV_POSTGRES` at it. The role needs to create databases:

```bash
export FLOOR_DEV_POSTGRES=postgres://me:secret@127.0.0.1:5432/postgres
```

## 6. Check it all works

```bash
floor new hello
cd hello
floor test
```

`floor new` prints the files it made. `floor test` builds the backend (the first build fetches `floor` from the registry) and runs its one test, which calls `GET /api/health`. A passing run ends with `test result: ok`.

Next: [Build your first backend](/docs/start/first-backend).
