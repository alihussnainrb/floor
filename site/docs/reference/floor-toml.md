---
title: "floor.toml"
description: "Every key of floor.toml: the project, the [backend] or [functions], [[sites]] and [[apps]], their defaults and limits, and how environments use the file."
---

`floor.toml` sits at the top of a repo, next to the backend's `Cargo.toml`. It says what
`floor build` and `floor deploy` build and ship to the project: a backend written with the
framework or functions, static sites, and other apps. Each is a target, packed into one `.floor` release
file.

```toml
project = "sac"
version = "1.5.0"

[backend]
mount = "sac.example.com/api"
health = "/api/health"
memory_mb = 128
cpu = 0.5
idle = "15m"
outbound = ["api.github.com"]

[[sites]]
name = "dashboard"
build = "bun install --frozen-lockfile && bun run build"
dir = "web/dist"
hostname = "sac.example.com"
spa = true

[[apps]]
name = "edge"
build = "bun build src/index.ts --compile --outfile dist/edge/edge"
dir = "dist/edge"
run = "./edge"
hostname = "edge.sac.example.com"
memory_mb = 128
```

An unknown key anywhere is an error, so a typo doesn't pass silently.

## Top level

### `project`

```toml
project = "sac"
```

Required. The project's slug. In an environment, the release goes to `<project>-<environment>`;
see [Environments](#environments).

### `version`

```toml
version = "1.5.0"
```

Optional. The release's version. Without it, the backend crate's version from `Cargo.toml`. The
commit is added: the release file is `sac-1.5.0+3f2c1ab.floor`.

## `[backend]`

The crate next to `floor.toml`, a backend written with the framework. `floor deploy` builds it,
packs its binary, and Floor runs it connected to the project's engine. Before the new version
starts, Floor runs `<binary> --migrate` as a step of the deploy; if that fails, the deploy stops
and the old version keeps serving.

### `mount`

```toml
mount = "sac.example.com/api"
```

Where it answers: one of the project's hostnames, and the path it serves under. The backend sees
the whole path (`/api/visits`), so its routes in `api/` line up with a mount at `/api`. Under the
dashboard's hostname, the dashboard calls it without CORS. A [domain of your
own](/docs/ship/deploy#use-your-own-domain) must be added to the project and proven first, or the
deploy stops and says which record is missing.

A path alone is on the project's own address. The default is `/api`:

```toml
mount = "/api"
```

The project's own address is where the backend serves already, else the one Floor gave the project
(`<project>.<Floor's domain for projects>`), else the only hostname the project has.
`floor projects show sac` lists them. With several of your own, a deploy that names none stops and
lists them.

A path is lower-case letters, digits, `-`, `_` and `.`, in segments, up to 100 characters.

### `name`

```toml
name = "api"
```

The target's name. Default `api`. Lower-case letters, digits and dashes, starting with a
letter, up to 40 characters.

### `build`

```toml
build = "cargo build --release --locked"
```

The build command, run in the folder of `floor.toml`. Default `cargo build --release --locked`.
When the crate has a `.sqlx/` folder (from `floor prepare`), the build runs with
`SQLX_OFFLINE=true`, so checked queries need no database.

The binary is the one Cargo makes for the crate's package name, under `CARGO_TARGET_DIR` or the
nearest `target/release`. Floor runs Linux binaries: build on Linux or in CI.

### `health`

```toml
health = "/api/health"
```

The path that must answer below 500 before the new version goes live. Default `/`. Every
backend also answers `/_floor/health`.

### `memory_mb`

```toml
memory_mb = 128
```

The most memory it may use, in MB. Default 256; 32 to 8192.

### `cpu`

```toml
cpu = 0.5
```

Cores. Default 1; 0.05 to 16.

### `idle`

```toml
idle = "15m"
```

Optional. Stop after this long with no request or trigger, and start again on the next one.
1 minute to 7 days. Without it, the backend keeps running.

### `outbound`

```toml
outbound = ["api.github.com"]
```

Optional. The only hosts it may reach: host names, addresses or CIDR ranges, at most 32.
Without it, it may reach anywhere. See [Sandbox and limits](/docs/ship/sandbox-and-limits).

## `[functions]`

The [functions](/docs/build/functions) next to `floor.toml`, in TypeScript or Rust, in place of
`[backend]`. It needs version 0.7 of the CLI. A project has one of these at most, because its
events go to one version. Every key is optional:

```toml
[functions]
mount = "/api"
memory_mb = 128
idle = "2m"
```

| Key | Default | |
|---|---|---|
| `mount` | `/api` | Where the routes answer, as for [the backend](#mount). Functions without routes need no address |
| `name` | `api` | The target's name |
| `build` | see below | The build command, run in this folder |
| `include` | | Files and folders the code reads as it runs, besides what's built: `["templates"]` |
| `memory_mb` | 256 | An instance's memory, 64 to 8192 |
| `cpu` | 1 | Cores |
| `idle` | `60s` | Stop an instance after this long with nothing to do: 10 seconds to 24 hours |
| `outbound` | anywhere on the internet | The only hosts it may reach |

The default build is `bun install --frozen-lockfile && bun run build`, or
`cargo build --release --locked` next to a `Cargo.toml` with no `package.json`. The release holds
what's built, `db/migrations` and what `include` names. It doesn't hold your source, `.env` or
`node_modules`.

## `[[sites]]`

Static files served on a hostname. Repeat the table for each site.

### `name`

Required. The target's name: lower-case letters, digits and dashes, starting with a letter, up
to 40 characters.

### `build`

Optional. The build command, run in the folder of `floor.toml` with the environment's build
variables (`VITE_API_URL`, say).

### `dir`

Required. The built files, relative to `floor.toml`. It must hold at least one file.

### `hostname`

One of the project's hostnames: a [domain of your own](/docs/ship/deploy#use-your-own-domain) must be
added and proven first, or the deploy stops and says which record is missing. A site serves a whole
hostname, not a path. Without it, the site
serves at the project's own address (see [`mount`](#mount)).

### `spa`

```toml
spa = true
```

Default `false`. With `true`, unknown paths get `index.html`, for a single-page app.

## `[[apps]]`

Any other app: a built folder and how to start it. It listens on `$PORT`. Repeat the table for
each app.

| Key | Required | |
|---|---|---|
| `name` | yes | the target's name, as for a site |
| `build` | no | the build command |
| `dir` | yes | the built app (a binary, or a bundle with its runtime), relative to `floor.toml` |
| `run` | yes | how to start it, run in that folder with `sh -c`: `./edge` |
| `hostname` | no | a hostname (`edge.sac.example.com`), a hostname and a path to mount it under (`sac.example.com/edge`), or a path on the project's own address (`/edge`); without it, that whole address |
| `health` | no | as for the backend; default `/` |
| `memory_mb` | no | as for the backend; default 256, 32 to 8192 |
| `cpu` | no | as for the backend; default 1, 0.05 to 16 |
| `idle` | no | stop after this long with no request; 1 minute to 7 days |
| `outbound` | no | as for the backend |

## What a running target gets

The backend and apps get the environment's variables (`floor deployments set-var`) and secrets
as environment variables, plus:

| Variable | |
|---|---|
| `PORT` | where to listen |
| `FLOOR_URL` | Floor's API, for an SDK |
| `FLOOR_PROJECT` | the project, `sac` or `sac-staging` |
| `FLOOR_ENVIRONMENT` | `production`, `staging`, … |
| `FLOOR_DEPLOYMENT` | the deployment's id |
| `DATABASE_URL` | when the project has a database |
| `FLOOR_LINK`, `FLOOR_LINK_TOKEN` | the engine's link, for the backend |

Functions get the environment's variables and secrets, `FLOOR_PROJECT`, `FLOOR_ENV`,
`FLOOR_DEPLOYMENT` and `DATABASE_URL`. The framework reads the rest of what Floor gives them.

Names that start with `FLOOR_` are Floor's, except these, which are yours to set:

- `FLOOR_CLIENT_ID` and `FLOOR_CLIENT_SECRET`: the service client an app calls Floor's API with.
- `FLOOR_LOG`, `FLOOR_LOG_FORMAT` and `FLOOR_DB_POOL`: the framework's [log filter and
  format](/docs/reference/app), and the size of its database pool.

## Environments

There is no environments section in `floor.toml`. The file names production's addresses, and
each environment is a project of its own, `<project>-<environment>` (`sac-staging`), with its own
data.

- **Make one** with `floor projects add-env sac staging`, and link its branch with
  `floor deployments link sac-staging <owner>/<repo> --branch staging`.
- **Deploy to one** with `floor deploy --env staging`. In GitHub Actions the branch decides: each
  environment is linked to its own.
- **Its addresses:** each target serves at `staging.<hostname>` (`staging.sac.example.com/api`),
  unless `floor.toml` names one of the environment's own hostnames. A target that names no
  hostname (`mount = "/api"`) serves at the environment's own address.
- **Builds** get that environment's build variables.

See [Environments](/docs/ship/environments) and [Deploy](/docs/ship/deploy).
