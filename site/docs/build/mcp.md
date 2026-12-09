---
title: "AI tools (MCP)"
description: "Connect Claude Code, Codex, Cursor, VS Code, OpenCode and other AI tools to your Floor over MCP: sign in with OAuth or a token, and know what the agent can do."
---

Every Floor runs an [MCP](https://modelcontextprotocol.io) server at `/mcp` (Streamable HTTP), so an AI coding tool can work with your Floor directly: read projects, deployments, logs, metrics, devices and the audit log, and - with a read-write token - change things the way you would in the console.

Your endpoint is your Floor's address plus `/mcp`: `https://app.usefloor.dev/mcp` on Floor's hosted service, `https://<your-floor>/mcp` on your own. `floor mcp config` prints the setup for each tool with your endpoint filled in.

## What the agent can do

Every tool is a call to Floor's own `/v1` API, made in-process with the token you connected. An agent can do exactly what its operator can, and no more: a read-only token stays read-only, and changes land in the audit log under the operator's name (the user agent is `floor-mcp (…)`).

Curated read tools:

| Tool | What it reads |
|---|---|
| `whoami` | the operator and token behind the connection |
| `list_projects`, `get_project` | your projects, or one by slug |
| `list_deployments`, `get_deployment` | releases deployed to Floor |
| `list_devices`, `get_device` | devices, their status and releases |
| `search_logs`, `query_metrics` | logs and metrics |
| `alerts` | what is firing |
| `audit_log` | who changed what |
| `list_releases`, `queues` | firmware releases and job queues |

One generic tool covers the rest: `call_api` (method, `/v1/…` path, JSON body) - the same API as the console, in the same shape as the [handlers reference](/docs/reference/handlers).

## Sign in

`/mcp` is for operators and customers of this Floor. Without a working token it answers `401` with `WWW-Authenticate: Bearer resource_metadata="…/.well-known/oauth-protected-resource/mcp"`: that is how MCP clients find the sign-in.

### With OAuth (the tool opens a browser)

1. The tool registers itself at `/oauth/register` (dynamic client registration, RFC 7591; public client, PKCE) and opens `/oauth/authorize?…&resource=<your floor>/mcp`.
2. Floor's sign-in page appears - sign in there. It shows the name the tool gave itself and the address the sign-in goes back to: continue only if you started this.
3. The tool gets an access token (`flp_…`) under your account, valid 30 days, read-only unless the tool asked for `floor:write`. It appears in **Settings → Tokens and AI tools**, where you can revoke it.

Use your Floor's own address (its `[server] public_url`) in the tool's config: the tool compares the resource it asked for with the one Floor names.

### With a personal access token

Make a token in the console (**Settings → Tokens and AI tools**) or with the CLI:

```bash
floor tokens create "Claude Code on my laptop" --scope read --days 90
```

The secret (`flp_…`) is shown once. A `read` token may only `GET`/`HEAD`; a `write` token may do whatever its operator can, except manage people. Tokens can be limited to areas (deploy writes, logs, ...) and to projects:

```bash
floor tokens create "Codex, looking at sac" --area watch --area deploys --project sac
```

## Set up your client

With OAuth, the config is just the URL; the client opens Floor's sign-in when it first connects. With a token, add the `Authorization: Bearer` header (or the client's env-var form).

### Claude Code

```bash
claude mcp add --transport http floor https://app.usefloor.dev/mcp
```

Then run `/mcp` in Claude Code and choose Authenticate. With a token instead:

```bash
claude mcp add --transport http floor https://app.usefloor.dev/mcp --header "Authorization: Bearer $FLOOR_TOKEN"
```

### Codex

In `~/.codex/config.toml`:

```toml
[mcp_servers.floor]
url = "https://app.usefloor.dev/mcp"
# bearer_token_env_var = "FLOOR_TOKEN"   # with a token; without it: codex mcp login floor
```

### Cursor

In `~/.cursor/mcp.json` (or `.cursor/mcp.json` for one project):

```json
{ "mcpServers": { "floor": { "url": "https://app.usefloor.dev/mcp" } } }
```

Cursor opens the sign-in when it first connects. With a token:

```json
{ "mcpServers": { "floor": { "url": "https://app.usefloor.dev/mcp",
  "headers": { "Authorization": "Bearer ${env:FLOOR_TOKEN}" } } } }
```

### VS Code (and GitHub Copilot)

In `.vscode/mcp.json`:

```json
{ "servers": { "floor": { "type": "http", "url": "https://app.usefloor.dev/mcp" } } }
```

VS Code asks you to authenticate when it starts the server.

### OpenCode

In `opencode.json` (or `~/.config/opencode/opencode.json`):

```json
{ "mcp": { "floor": { "type": "remote", "url": "https://app.usefloor.dev/mcp", "enabled": true } } }
```

Then `opencode mcp auth floor` opens the browser sign-in.

### Gemini CLI

In `~/.gemini/settings.json`:

```json
{ "mcpServers": { "floor": { "httpUrl": "https://app.usefloor.dev/mcp" } } }
```

Then `/mcp auth floor` in Gemini CLI.

### Windsurf

Windsurf has no remote HTTP MCP of its own; `mcp-remote` bridges it. In `~/.codeium/windsurf/mcp_config.json`:

```json
{ "mcpServers": { "floor": { "command": "npx", "args": ["-y", "mcp-remote", "https://app.usefloor.dev/mcp"] } } }
```

### Any other client

Point it at your Floor's `/mcp` over Streamable HTTP, with OAuth (it will find the sign-in from the `401`) or an `Authorization: Bearer <token>` header. The JSON most clients take:

```json
{ "mcpServers": { "floor": { "type": "http", "url": "https://app.usefloor.dev/mcp",
  "headers": { "Authorization": "Bearer <token>" } } } }
```

## Notes

- MCP sessions live in floord's memory: a restart ends them and clients start a new one by themselves.
- `/mcp` checks the `Host` header against the issuer's host (and localhost), against DNS rebinding.
- Answers longer than 100 kB are cut, and say so - ask for less with a `limit`.
