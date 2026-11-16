# Packages: our own Cargo and npm registries

Floor hosts InLights' own crates and npm packages, so they stay private instead of going to
crates.io or npmjs. Everything is under one address:

| What | Where |
|---|---|
| Cargo's registry | `https://floor.inlights.ai/packages/cargo/` |
| npm's registry, for `@inlights/…` | `https://floor.inlights.ai/packages/npm/` |
| The console's Packages page | `https://floor.inlights.ai/packages` |

Nothing is readable without a Floor token:
- **Operators** read and publish, with their access token (`flp_…`, from the console's Settings).
  A read-only token only installs.
- **A CI run** installs with the deploy token it already gets from GitHub's sign-in; it can't
  publish.

Everything is kept in floord's database, the files too: they're small (a crate or a tarball,
50 MB at most), go out with the database's backups, and a version is never listed without its
file. A published version never changes; publish a new one. Yanking a version keeps it
installable for lockfiles that have it, but nothing new picks it.

## Rust

Once per repo, `.cargo/config.toml`:

```toml
[registries.floor]
index = "sparse+https://floor.inlights.ai/packages/cargo/"
credential-provider = "cargo:token"
```

Once per machine, with your access token:

```bash
cargo login --registry floor
```

In CI, set `CARGO_REGISTRIES_FLOOR_TOKEN` instead. Then:

```toml
# Cargo.toml of a crate we publish: never to crates.io by mistake
[package]
publish = ["floor"]

# Cargo.toml of a crate that uses one
[dependencies]
floor = { version = "0.3", registry = "floor" }
```

```bash
cargo publish --registry floor
cargo yank --registry floor floor@0.3.1
```

**Floor in Rust is one crate, `floor`**, as Next.js is `next`: its features pick the part
(the framework by default; `build` for a backend's build.rs, `client` for Floor's API client,
`cli` for the command-line tool, `worker` for Wasm workers). It's published here with
`floor-macros`, the attributes it uses inside (a compiler rule: a crate of macros holds only
macros), which nobody adds themselves. Publish `floor-macros` first, then `floor`, each at the
version in its Cargo.toml (`publish = ["floor"]`). The CLI from here:
`cargo install floor --registry floor --features cli`. A backend
`floor new` makes depends on it from here.

The crates it replaced (`floor-build`, `floor-link`, `floor-sdk`, `inlights-floor`,
`inlights-floor-api`) are yanked: lockfiles that have them still build, nothing new picks them.

`-` and `_` count as the same in crate names, as on crates.io: `floor_macros` can't be
published next to `floor-macros`.

## JavaScript and TypeScript

Once per repo, `.npmrc` (Bun and npm both read it):

```ini
@inlights:registry=https://floor.inlights.ai/packages/npm/
//floor.inlights.ai/packages/npm/:_authToken=${FLOOR_TOKEN}
```

With `FLOOR_TOKEN` set to your access token (in CI, the deploy token):

```bash
bun add @inlights/floor
bun publish          # or npm publish
npm whoami           # who Floor sees
```

Only scoped packages are here (`npm_scopes`, `@inlights` by default); everything else (React,
Vite) still installs from npmjs.

## API

| Route | Who | What |
|---|---|---|
| `/packages/cargo/config.json`, `/packages/cargo/<index path>` | readers | Cargo's sparse index |
| `GET /packages/cargo/api/v1/crates/{name}/{version}/download` | readers | A `.crate` |
| `PUT /packages/cargo/api/v1/crates/new` | operators | `cargo publish` |
| `DELETE …/{name}/{version}/yank`, `PUT …/unyank` | operators | `cargo yank` |
| `GET /packages/npm/@inlights%2fsdk` | readers | A package's versions |
| `GET /packages/npm/@inlights/sdk/-/sdk-1.0.0.tgz` | readers | A tarball |
| `PUT /packages/npm/@inlights%2fsdk` | operators | `npm publish` / `bun publish` |
| `GET /v1/packages` | operators | Every package, for the console |
| `GET /v1/packages/{registry}/{name}` | operators | A package's versions, tags and install lines |
| `POST /v1/packages/{registry}/{name}/versions/{version}/yank` | operators | `{"yanked": true}` |

## Configuration

```toml
[packages]
npm_scopes = ["@inlights"]
```
