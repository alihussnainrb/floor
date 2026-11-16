# AI tools (MCP) and access tokens

Floor runs an MCP server at `/mcp` (Streamable HTTP), so Claude Code, Codex, Cursor and other
agents can work with Floor: read status, deployments, logs, metrics, devices and the audit log,
and (with a read-write token) change things the way the console does.

`floor mcp config` prints the setup for each tool, with your endpoint filled in.

## How it works

- **Every tool is a call to Floor's own `/v1` API.** It's made in-process, with the caller's
  token. An agent can do exactly what its operator can, and no more:
  - a read-only token stays read-only;
  - changes land in the audit log under the operator's name, with the user agent `floor-mcp (…)`.
- **Curated read tools:**
  - `whoami`;
  - `list_projects`, `get_project`;
  - `list_deployments`, `get_deployment`;
  - `list_workers`, `worker_logs`;
  - `list_devices`, `get_device`;
  - `search_logs`, `query_metrics`;
  - `alerts`, `audit_log`;
  - `list_releases`, `queues`, `maps_status`.
- **One generic tool for the rest:** `call_api` (method, `/v1/…` path, JSON body).
- **Only operators can use `/mcp`.** Without a working token it answers 401 with
  `WWW-Authenticate: Bearer resource_metadata="…/.well-known/oauth-protected-resource/mcp"`.
  That is how MCP clients find the sign-in.

## Signing in

### With a personal access token

Make a token in the console (Floor itself › Settings › Tokens and AI tools) or with the CLI:

```bash
floor tokens create "Claude Code on my laptop" --scope read --days 90
```

The secret (`flp_…`) is shown once. Floor keeps only its SHA-256.

- **`read`** tokens may only `GET` and `HEAD`. Reading database and cache passwords, and
  linking a WhatsApp number, count as writes.
- **`write`** tokens may do whatever their operator can, except manage people: users, invites,
  access tokens and sign-in clients need a signed-in operator.
- **Areas:** a token can be limited to some parts of Floor, each read or write. In the console,
  pick what it's for (Publish packages, Install packages, Deploy from a script, Look only,
  Everything) or Custom; from the CLI, `--area`:
  ```bash
  floor tokens create "cargo publish on my laptop" --area packages:write --days 90
  floor tokens create "Codex, looking at sac" --area watch --area deploys --project sac
  ```
  | Area | Routes (after `/v1`, or after `/v1/projects/{slug}`) |
  |---|---|
  | `packages` | `/packages/…` (Cargo, npm): read installs, write publishes |
  | `deploys` | deployments, bundles, build-env, repos, deploy-variables, workers, backends |
  | `data` | database, cache, kv, blobs, queues, jobs, cron, secrets, webhooks, realtime, ingest |
  | `devices` | devices, claim-codes, releases, signing-keys, media, mqtt |
  | `messages` | messages, whatsapp, email, templates, ai, ocr |
  | `maps` | maps |
  | `watch` | logs, metrics, alerts, audit |
  | `platform` | everything else: projects, settings, gateway, backups, users |

  Outside its areas a token gets 403 with the areas it has. The MCP server takes any token; each
  tool call is checked against the token's areas like any other request.
- **Projects** (`--project sac`, repeatable): a token limited to projects reaches only routes
  under those projects' `/v1/projects/{slug}`, plus the package registries, which belong to no
  project. Routes across projects (the device list, logs, maps) are then out of its reach.
- **A token stops working** when:
  - it expires;
  - it is revoked (`floor tokens revoke <id>`);
  - its operator is disabled or stops being an operator;
  - its operator signs out everywhere or changes their password.

Tokens work across the API (within their areas), so the CLI (`FLOOR_TOKEN`) and scripts can use them too.

- Only a signed-in operator can make tokens: a token can't make tokens, and the admin token
  belongs to no one.
- Any operator can list and revoke any token, to stop a leaked one.

### With OAuth (the tool opens a browser)

1. The tool reads the protected-resource metadata. Then it reads
   `/.well-known/oauth-authorization-server` and registers itself at `/oauth/register`
   (dynamic client registration, RFC 7591). The registration is a public client using PKCE.
   Its redirect must go back to this machine (`http://localhost`, `127.0.0.1` or `[::1]`, any
   port) or to an AI tool's own site (claude.ai, claude.com, chatgpt.com, chat.openai.com).
2. It opens `/oauth/authorize?…&resource=<floor>/mcp`. An AI tool always gets Floor's sign-in
   page. The page shows the name the tool gave itself, a warning to continue only if you
   started this, and the exact address the sign-in goes back to. Only a platform operator can
   finish it: the password is the consent.
3. The code becomes an access token for the operator: `flp_…`, valid for 30 days, with no
   refresh token.
   - It's read-only unless the tool asks for `floor:write`.
   - The token shows up in Settings → Access tokens as "<tool> (signed in <date>)", where it
     can be revoked.
   - If the code is presented twice, the token it made is revoked.
   - `/oauth/revoke` revokes it too (for the client that got it).

The `resource` must be this Floor's own `/mcp` (or its issuer). Use the issuer's address (the
`[server] public_url`) in the tool's config: the tool compares the resource it asked for with
the one Floor names.

Registration is open to anyone, as RFC 7591 intends, so:
- it's capped at 30 registrations an hour, and 5 per address;
- a registered client nobody signed in to within a day is pruned, as is one unused for 90 days.

## Setup per tool

**Claude Code** with OAuth: add the server, then run `/mcp` in Claude Code and choose
Authenticate.

```bash
claude mcp add --transport http floor https://floor.example/mcp
```

**Claude Code** with a token instead:

```bash
claude mcp add --transport http floor https://floor.example/mcp --header "Authorization: Bearer $FLOOR_TOKEN"
```

**Codex** reads `~/.codex/config.toml`:

```toml
[mcp_servers.floor]
url = "https://floor.example/mcp"
bearer_token_env_var = "FLOOR_TOKEN"   # or leave out and run: codex mcp login floor
```

**Cursor** reads `~/.cursor/mcp.json`:

```json
{ "mcpServers": { "floor": { "url": "https://floor.example/mcp",
  "headers": { "Authorization": "Bearer ${env:FLOOR_TOKEN}" } } } }
```

## Notes

- MCP sessions live in floord's memory. A restart ends them, and clients start a new one by
  themselves.
- `/mcp` checks the `Host` header against the issuer's host (and localhost) against DNS
  rebinding.
- Answers longer than 100 kB are cut, and say so. Ask for less with a `limit`.
