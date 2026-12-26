# Packages: Floor's crates, npm package and releases

Floor's code is public, so its packages go where everyone else's do:

| What | Where | Published by |
|---|---|---|
| The Rust crate `usefloor` (library `floor`) and `usefloor-macros` | crates.io | `cli-release`, with trusted publishing |
| The TypeScript SDK `@usefloor/floor` | npmjs | `sdk-release`, with trusted publishing |
| The floor CLI's builds | floord, at `/packages/binaries/floor/` | `cli-release`, with GitHub's OIDC token |
| floord's releases, for self-hosting | GitHub releases, and floord at `/packages/binaries/floord/` | `floord-release`, with GitHub's OIDC token |
| The CLI's installers | floord, at `/install.sh` and `/install.ps1` | built into floord |

Only built programs stay on Floor, so `curl -fsSL https://usefloor.dev/install.sh | sh` works on a
new machine with nothing else set up. floord's releases go there too, next to the GitHub
release that `floor server install` downloads from. floord used to host Cargo and npm registries too; they
were removed on 2026-12-05 (migration `20261205000005`), with what they held.

**Floor in Rust is one crate**, as Next.js is `next`. On crates.io it's `usefloor` (`floor`
was taken), and its library is `floor`, so code says `use floor::…`:

```toml
[dependencies]
floor = { package = "usefloor", version = "0.7" }
```

Its features pick the part: the framework by default; `build` for a backend's build.rs,
`client` for Floor's API client, `cli` for the command-line tool
(`cargo install usefloor --features cli`). `usefloor-macros` holds the attributes it uses inside
(a compiler rule: a crate of macros holds only macros); nobody adds it themselves. Publish it
first, then `usefloor`, both at the same version.

## Releasing

A merge is all it takes for a beta, and a merge plus one approval for a stable version:

1. A merge to `main` passes CI and is deployed.
2. `deploy` starts `release`, which publishes a **beta** of each package the merge changed, such as
   `cli-v0.8.0-beta.1`. Changes to `.md` files alone make none.
3. If the version in a package's files isn't out yet, `release` also starts a run named "Approve
   cli as stable". It waits for a reviewer: GitHub sends them a mail, and **Review deployments** in
   the run lets it go. A later merge that changes the package replaces the run with a newer one.

So to release a stable version, raise it in the package's files in any pull request:

| Package | Its version is in | Its workflow and tag |
|---|---|---|
| `functions` | `sdk-functions/package.json`, and `FUNCTIONS` in `crates/floor/src/bin/floor/new_ts.rs` | `functions-release`, `functions-v*` |
| `sdk` | `sdk-ts/package.json`, and its CHANGELOG | `sdk-release`, `sdk-v*` |
| `cli` | `crates/floor/Cargo.toml`, `crates/floor-macros/Cargo.toml`, twice in `Cargo.toml`, `Cargo.lock` | `cli-release`, `cli-v*` |
| `device-sdk` | see [devices.md](devices.md), with notes in `docs/releases/` | `device-sdk-release`, `device-sdk-v*` |
| `floord` | `Cargo.toml` (the workspace), `Cargo.lock` | `floord-release`, `floord-v*` |

- **A beta's number** is written only while it's built ([deploy/release.sh](../deploy/release.sh)):
  the files' version while that isn't out, otherwise the next patch. `deploy/release.sh plan` shows
  what a commit would release.
- **Who gets betas:** only who asks for one. npm tags them `beta`, crates.io and the installers
  never pick one by themselves. The CLI's and floord's betas are on GitHub only, because Floor keeps
  `/packages/binaries` in its database.
- **Order:** approve `functions` before `cli`. A stable `cli-release` stops while the
  `@usefloor/functions` that `floor new --ts` asks for isn't on npm; run its failed job again after.
- **The approval** is the GitHub environment `stable-release` with required reviewers. Without them,
  `release` refuses to release anything stable.
- **By hand:** Actions › `release` › Run workflow asks for a package's approval again (GitHub drops
  a run that waited 30 days). Each `*-release` workflow also takes a tag, for a version such as
  `0.8.0-rc.1` that is in the files as it is.
- **When a release fails,** run its failed jobs again. A version that's out already stays as it is.

The workflows keep their file names: npm, crates.io and Floor each trust one by its name. They're
started with `workflow_dispatch`, because a tag pushed with GitHub's own token starts nothing and
crates.io takes nothing from `workflow_run`.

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
  "https://app.usefloor.dev/packages/binaries/floor/0.2.0?description=The%20floor%20command-line%20tool"
```

The floor CLI's `cli-release` workflow does that for every version that isn't a beta, with no secret: it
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
| `GET /v1/admin/packages` | operators | Every program, for the console |
| `GET /v1/admin/packages/binaries/{name}` | operators | A program's versions and install lines |
| `POST /v1/admin/packages/binaries/{name}/versions/{version}/yank` | operators | `{"yanked": true}` |
| `DELETE /v1/admin/packages/binaries/{name}` | operators | Remove a program, every version and file |

Publishing with an access token takes one that may publish packages: Publish CLI releases in the
console, or `floor tokens create "cli release" --area packages:write`.
