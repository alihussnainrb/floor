# Packages: our own Cargo, npm and binaries registries

Floor hosts your own crates and npm packages, so they stay private instead of going to
crates.io or npmjs, and our programs' builds (the floor CLI). Everything is under one address:

| What | Where |
|---|---|
| Cargo's registry | `https://usefloor.dev/packages/cargo/` |
| npm's registry, for `@usefloor/…` | `https://usefloor.dev/packages/npm/` |
| Programs (binaries) | `https://usefloor.dev/packages/binaries/` |
| The floor CLI's installers | `https://usefloor.dev/install.sh`, `…/install.ps1` |
| The console's Packages page | `https://usefloor.dev/packages` |

**Anyone may install**, with no token: crates, npm packages and programs alike. Laptops and CI
need only the registry's address. A published crate is its source, so nothing private goes
here.

**Publishing, yanking and deleting** take an operator's access token (`flp_…`, from the
console's Settings). A token for packages alone is the safest for a laptop or a publish job:
Publish packages in the console, or `floor tokens create "cargo publish" --area
packages:write`; it can't touch anything else.

Everything is kept in floord's database, the files too: they're small (a crate or a tarball,
50 MB at most), go out with the database's backups, and a version is never listed without its
file. A published version never changes; publish a new one. Yanking a version keeps it
installable for lockfiles that have it, but nothing new picks it.
Deleting a package (Delete on its page in the console, or `DELETE
/v1/packages/{registry}/{name}`) removes every version and file for good: anything that still
names it stops building, so it's for packages nobody should use.

## Rust

Once per repo, `.cargo/config.toml`:

```toml
[registries.floor]
index = "sparse+https://usefloor.dev/packages/cargo/"
```

That's all a build needs. A machine that fetched the registry while it still asked for a token
(before 2026-11-18) keeps Cargo's old copy of its `config.json` and fails with "authenticated
registries require a credential-provider": delete
`$CARGO_HOME/registry/index/usefloor.dev-*/config.json` (`~/.cargo/…` by default) once,
and Cargo fetches the new one.

Only where you publish, once per machine, with a Publish packages token (in CI, set
`CARGO_REGISTRIES_FLOOR_TOKEN` instead):

```bash
cargo login --registry floor
```

Then:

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
`cli` for the command-line tool). It's published here with
`floor-macros`, the attributes it uses inside (a compiler rule: a crate of macros holds only
macros), which nobody adds themselves. Publish `floor-macros` first, then `floor`, each at the
version in its Cargo.toml (`publish = ["floor"]`). The CLI from here:
`cargo install floor --registry floor --features cli`. A backend
`floor new` makes depends on it from here.

`-` and `_` count as the same in crate names, as on crates.io: `floor_macros` can't be
published next to `floor-macros`.

## JavaScript and TypeScript

Once per repo, `.npmrc` (Bun and npm both read it):

```ini
@usefloor:registry=https://usefloor.dev/packages/npm/
```

```bash
bun add @usefloor/floor   # no token
```

Only where you publish, add `//usefloor.dev/packages/npm/:_authToken=${FLOOR_TOKEN}` to
`.npmrc`, with `FLOOR_TOKEN` a Publish packages token:

```bash
bun publish          # or npm publish
npm whoami           # who Floor sees
```

Only scoped packages are here (`npm_scopes`, `@usefloor` by default); everything else (React,
Vite) still installs from npmjs.

## Programs (binaries)

A program's version is a set of files, one per platform: the floor CLI's
`floor-0.2.0-x86_64-unknown-linux-gnu.tar.gz`, `…-aarch64-apple-darwin.tar.gz`,
`…-x86_64-pc-windows-msvc.zip` and so on. **Anyone may download them**, no token: a binary holds
no secrets and does nothing without a Floor sign-in, and a new machine has no token yet. That's
what lets a laptop or a CI run install the CLI with

```bash
curl -fsSL https://usefloor.dev/install.sh | sh     # Windows: irm https://usefloor.dev/install.ps1 | iex
```

floord serves those installers (from [deploy/](../deploy/install-floor.sh)) with its own address in
them. They read `/packages/binaries/floor/latest`, then download the build for the machine and
the version's `SHA256SUMS`, and check one against the other.

Operators publish a version as one tar of its files (a `SHA256SUMS` in it is checked against
them, then dropped: floord makes its own from what it stored):

```bash
tar -cf floor.tar -C dist .
curl -fsS -X PUT --data-binary @floor.tar -H "Authorization: Bearer $FLOOR_TOKEN" \
  "https://usefloor.dev/packages/binaries/floor/0.2.0?description=The%20floor%20command-line%20tool"
```

The floor CLI's `cli-release` workflow does that on every `cli-v*` tag, with no secret: it
sends GitHub's own OIDC token (audience: Floor's URL), and Floor takes it because the workflow
is a **trusted publisher** of `binaries/floor`. GitHub's signature is checked as for deploys, and
the token's `repository` and `job_workflow_ref` must name the workflow. Trusted publishers are
set in floord's config, and a publisher may only publish, not yank or delete:

```toml
[[packages.trusted_publishers]]       # the default
repository = "inlights3/floor"
workflow = ".github/workflows/cli-release.yml"
packages = ["binaries/floor"]         # registry/name; also cargo/<crate>, npm/@usefloor/<pkg>
```

A version is 400 MB at most, a file 150 MB. Yanking one (the
console's package page) makes `latest` skip it; it still downloads by version.

## API

| Route | Who | What |
|---|---|---|
| `/packages/cargo/config.json`, `/packages/cargo/<index path>` | readers | Cargo's sparse index |
| `GET /packages/cargo/api/v1/crates/{name}/{version}/download` | readers | A `.crate` |
| `PUT /packages/cargo/api/v1/crates/new` | operators | `cargo publish` |
| `DELETE …/{name}/{version}/yank`, `PUT …/unyank` | operators | `cargo yank` |
| `GET /packages/npm/@usefloor%2fsdk` | readers | A package's versions |
| `GET /packages/npm/@usefloor/sdk/-/sdk-1.0.0.tgz` | readers | A tarball |
| `PUT /packages/npm/@usefloor%2fsdk` | operators | `npm publish` / `bun publish` |
| `GET /packages/binaries/{name}/latest` | anyone | The newest version that isn't yanked or a prerelease, as text |
| `GET /packages/binaries/{name}/{version}/{file}` | anyone | A file; `SHA256SUMS` lists them all |
| `PUT /packages/binaries/{name}/{version}` | operators | Publish: a tar of the version's files |
| `GET /install.sh`, `GET /install.ps1` | anyone | The floor CLI's installers |
| `GET /v1/packages` | operators | Every package, for the console |
| `GET /v1/packages/{registry}/{name}` | operators | A package's versions, tags and install lines |
| `POST /v1/packages/{registry}/{name}/versions/{version}/yank` | operators | `{"yanked": true}` |

## Configuration

```toml
[packages]
npm_scopes = ["@usefloor"]
```

The scopes are checked when installing too, so a Floor that published under another scope
keeps it in the list (`npm_scopes = ["@usefloor", "@old"]`) until nothing installs from it.
