# AI tools (MCP) and access tokens

Floor runs an MCP server at `/mcp` (Streamable HTTP), so Claude Code, Codex, Cursor and other
agents can work with Floor: read deployments, functions, logs, alerts, devices, releases and queues, and
(with a read-write token) change things the way the console does.

`floor mcp config` prints the setup for each tool, with your endpoint filled in.

## How it works

- **Every tool is a call to Floor's own `/v1` API.** It's made in-process, with the caller's
  token. An agent can do exactly what its operator can, and no more:
  - a read-only token stays read-only;
  - changes land in the audit log under the operator's name, with the user agent `floor-mcp (…)`.
- **Curated read tools:**
  - `whoami`;
  - `list_projects`, `get_project`;
  - `list_domains`: the project's hostnames, how far each is and the DNS records it needs;
  - `list_deployments`, `get_deployment` (with what its code changes in who may do what);
  - `list_roles`: the project's roles and, with organizations on, theirs with their permissions,
    who sets them and the routes that check them;
  - `get_functions`: the live version, its handlers' counts, the latest failures and instances as
    JSON, then the newest lines the functions printed as text (`lines`, 100 unless it says);
  - `list_function_calls`: the last day's calls, a line each, by kind, result, cold start or a
    search; `get_function_call`: one of them as JSON, with its tries, timing and printed lines;
  - `list_devices` (search, state, type, organization, firmware): counts of every match from
    `fleet/counts`, and a page of the devices with `next` for the one after
    ([the device list](devices.md#the-device-list)); `get_device` (with its configuration);
  - `search_logs`, one line of text per entry;
  - `alerts`, by rule: a thousand gateways offline are one entry with a count and the first ten;
  - `list_releases`, `queues`;
  - `database_tables`, and `run_sql`: one statement in a read-only transaction. It goes through
    `POST …/sql/run`, so a look-only connection can't use it;
  - `device_logs`, `device_diagnostics`: a Linux device's own logs and a health check, through
    Floor Connect;
  - `search_docs`, `read_doc`.
- **Tools that control a Linux device:** `device_exec`, `device_read_file`, `device_write_file`,
  `device_shell_open`, `device_shell`, `device_shell_close`, and `device_screenshot`, which answers
  with an image. They need a token that may write
  and the project's switch, which an owner turns on in the console ([Floor
  Connect](devices.md#ai-tools)). Calls through `/mcp` carry `floor_identity::ai_tools::ThroughMcp`
  to the API, so a personal access token counts as an AI tool there too.
- **`project` can be left out** of `alerts`, `queues`, `list_releases`, `list_deployments` and
  `search_logs`: a customer then gets each of their projects in turn (up to 20), a super user
  all of Floor's.
- **`query_metrics`, `audit_log` and `backup_status` are for super users**, whose API they read.
  Nobody else is offered them.
- **Answers are short.** JSON comes without spacing, and one over 100 kB is cut: a list between
  items, with how many there were.
- **Two tools for the rest:** `list_api` finds an endpoint (`crates/mcp/src/api.txt`, which a test
  holds to the routes in the code: a new project route needs a line there), and `call_api` calls
  it (method, `/v1/…` path, JSON body).
- **Only signed-in people can use `/mcp`:** super admins, and customers for their own team's
  projects. Without a working token it answers 401 with
  `WWW-Authenticate: Bearer resource_metadata="…/.well-known/oauth-protected-resource/mcp"`.
  That is how MCP clients find the sign-in.

## Signing in

### With a personal access token

Make a token in the console (Floor itself › Settings › Tokens and AI tools) or with the CLI:

```bash
floor tokens create "Claude Code on my laptop" --scope read --days 90
```

The secret (`flp_…`) is shown once. Floor keeps only its SHA-256.

- **`read`** tokens may only `GET` and `HEAD`. Reading a secret value (database and cache
  passwords, a build's variables) counts as a write.
- **`write`** tokens may do whatever their operator can, except manage people: users, teams,
  invites, access tokens and sign-in clients need someone signed in.
- **Areas:** a token can be limited to some parts of Floor, each read or write. In the console,
  pick what it's for (Publish CLI releases, Deploy from a script, Look only,
  Everything) or Custom; from the CLI, `--area`:
  ```bash
  floor tokens create "cargo publish on my laptop" --area packages:write --days 90
  floor tokens create "Codex, looking at sac" --area watch --area deploys --project sac
  ```
  | Area | Routes (after `/v1`, or after `/v1/projects/{slug}`) |
  |---|---|
  | `packages` | `/packages/…` (Cargo, npm): read installs, write publishes |
  | `deploys` | deployments, bundles, build-env, repos, deploy-variables, backends |
  | `data` | database, cache, kv, blobs, queues, jobs, cron, secrets, webhooks, realtime, ingest |
  | `devices` | devices, claim-codes, releases, signing-keys, media, mqtt |
  | `messages` | messages, messaging (providers), email, templates, ai |
  | `watch` | logs, metrics, alerts, audit |
  | `platform` | everything else: projects, settings, gateway, backups, users |

  Outside its areas a token gets 403 with the areas it has. The MCP server takes any token; each
  tool call is checked against the token's areas like any other request.
- **Projects** (`--project sac`, repeatable): a token limited to projects reaches only routes
  under those projects' `/v1/projects/{slug}`, plus the package registries, which belong to no
  project. Routes across projects (the device list, logs) are then out of its reach.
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
   port) or to a tool's own callback: Claude, ChatGPT, Cursor and VS Code
   (`AGENT_CALLBACKS` in `identity/src/oauth.rs`). Tools register every address any of their
   versions might use: Floor keeps the ones it allows, leaves the rest out of its answer, and
   refuses only a tool with none left. A loopback address may sign in on another port than it
   registered (RFC 8252).
2. It opens `/oauth/authorize?…&resource=<floor>/mcp`. An AI tool always lands on the console's
   allow page (`/ai/allow`), after the usual console sign-in. The page shows the name the tool
   gave itself (with a warning when Floor doesn't know it), who is signed in, and where the
   answer goes: "on this computer" for a loopback address, or the hosted tool's own address,
   checked by Floor. The person picks:
   - the projects it reaches: all of them (now and later), or only chosen ones;
   - **Look only** (`floor:read`) or **Look and change** (`floor:write`, only if the tool asked
     for it, and not when the team holds AI tools to look only);
   - how long it stays connected: 7, 30 or 90 days.
   Nothing is allowed until **Allow**. **Cancel** drops the request.
3. The code becomes an access token for that person: `flp_…`, with those projects, that access
   and that lifetime, and no refresh token.
   - A token for some projects lists only those in `GET /v1/projects`.
   - No AI tool reads secret values or deletes a project: those need a console session.
   - The tool shows up under **AI tools** (team sidebar) with every call it made through
     `/mcp` (refused ones too, kept 30 days), and can be disconnected there or under Tokens.
   - If the code is presented twice, the token it made is revoked.
   - `/oauth/revoke` revokes it too (for the client that got it).

A team's owners set two rules under AI tools: **Look only for every tool** (tools connected
already are held to it too) and **Email owners when someone connects one** (on by default).

The `resource` must be this Floor's own `/mcp` (or its issuer). Use the issuer's address (the
`[server] public_url`) in the tool's config: the tool compares the resource it asked for with
the one Floor names.

Registration is open to anyone, as RFC 7591 intends, so:
- it's capped at 120 registrations an hour, and 20 per address in 15 minutes;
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

- There are no MCP sessions: every request stands alone and is answered with JSON, so a restart
  or a deploy disconnects nobody. `GET /mcp` (a stream) answers 405.
- An AI tool connects to an account in a team. A browser signed in as a super user is asked to
  sign in with one. With an admin address of its own (`server.admin_url`), a super user's token
  works at that address's `/mcp`.
- `/mcp` checks the `Host` header against the issuer's host (and localhost) against DNS
  rebinding.
- Answers longer than 100 kB are cut, and say so. Ask for less with a `limit`.
