# Packages: Floor's crates, npm package and releases

Floor's code is public, so its packages go where everyone else's do:

| What | Where | Published by |
|---|---|---|
| The Rust crate `usefloor` (library `floor`) and `usefloor-macros` | crates.io | `cli-release` on a `cli-v*` tag (`CARGO_REGISTRY_TOKEN` secret) |
| The TypeScript SDK `@usefloor/floor` | npmjs | `sdk-release` on an `sdk-v*` tag (`NPM_TOKEN` secret) |
| The floor CLI's builds | floord, at `/packages/binaries/floor/` | `cli-release`, with GitHub's OIDC token |
| floord's releases, for self-hosting | GitHub releases, and floord at `/packages/binaries/floord/` | `floord-release` on a `floord-v*` tag, with GitHub's OIDC token |
| The CLI's installers | floord, at `/install.sh` and `/install.ps1` | built into floord |

Only built programs stay on Floor, so `curl -fsSL https://usefloor.dev/install.sh | sh` works on a
new machine with nothing else set up. floord's releases go there too, next to the GitHub
release that `deploy/install-floord.sh` downloads from by default (`FLOOR_URL` points it at a
Floor's packages instead). floord used to host Cargo and npm registries too; they
were removed on 2026-12-05 (migration `20261205000005`), with what they held.

**Floor in Rust is one crate**, as Next.js is `next`. On crates.io it's `usefloor` (`floor`
was taken), and its library is `floor`, so code says `use floor::…`:

```toml
[dependencies]
floor = { package = "usefloor", version = "0.6" }
```

Its features pick the part: the framework by default; `build` for a backend's build.rs,
`client` for Floor's API client, `cli` for the command-line tool
(`cargo install usefloor --features cli`). `usefloor-macros` holds the attributes it uses inside
(a compiler rule: a crate of macros holds only macros); nobody adds it themselves. Publish it
first, then `usefloor`, both at the same version.

## The floor CLI's releases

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
is a **trusted publisher** of `binaries/floor` (and `floord-release` of `binaries/floord`). GitHub's signature is checked as for deploys, and
the token's `repository` and `job_workflow_ref` must name the workflow. Trusted publishers are
set in floord's config, and a publisher may only publish, not yank or delete:

```toml
[[packages.trusted_publishers]]       # the defaults
repository = "alihussnainrb/floor"
workflow = ".github/workflows/cli-release.yml"
packages = ["binaries/floor"]         # registry/name

[[packages.trusted_publishers]]
repository = "alihussnainrb/floor"
workflow = ".github/workflows/floord-release.yml"
packages = ["binaries/floord"]
```

A version is 400 MB at most, a file 150 MB. Yanking one (the
console's CLI releases page) makes `latest` skip it; it still downloads by version.

## API

| Route | Who | What |
|---|---|---|
| `GET /packages/binaries/{name}/latest` | anyone | The newest version that isn't yanked or a prerelease, as text |
| `GET /packages/binaries/{name}/{version}/{file}` | anyone | A file; `SHA256SUMS` lists them all |
| `PUT /packages/binaries/{name}/{version}` | operators, trusted publishers | Publish: a tar of the version's files |
| `GET /install.sh`, `GET /install.ps1` | anyone | The floor CLI's installers |
| `GET /v1/packages` | operators | Every program, for the console |
| `GET /v1/packages/binaries/{name}` | operators | A program's versions and install lines |
| `POST /v1/packages/binaries/{name}/versions/{version}/yank` | operators | `{"yanked": true}` |
| `DELETE /v1/packages/binaries/{name}` | operators | Remove a program, every version and file |

Publishing with an access token takes one that may publish packages: Publish CLI releases in the
console, or `floor tokens create "cli release" --area packages:write`.
