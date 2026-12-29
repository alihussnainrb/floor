---
title: "AI tools (MCP)"
description: "Connect Claude Code, Codex, Cursor, VS Code, OpenCode and other AI tools to your Floor over MCP: sign in with OAuth or a token, and know what the agent can do."
---

Every Floor runs an [MCP](https://modelcontextprotocol.io) server at `/mcp` (Streamable HTTP), so an AI coding tool can work with your Floor directly: read your projects, deployments, functions, logs, alerts, devices, releases and queues, search these docs, and - with a read-write token - change things the way you would in the console. On Linux devices with [Floor Connect](/docs/services/floor-connect) it can read the system's logs and check the device's health, and, once an owner allows it, run commands there.

Your endpoint is your Floor's address plus `/mcp`: `https://app.usefloor.dev/mcp` on Floor's hosted service, `https://<your-floor>/mcp` on your own. `floor mcp config` prints the setup for each tool with your endpoint filled in.

## What the agent can do

Every tool is a call to Floor's own `/v1` API, made in-process with the token you connected. An agent can do exactly what you can, and no more: it reaches your team's projects, a read-only token stays read-only, and changes land in the audit log under your name (the user agent is `floor-mcp (…)`).

Curated read tools:

| Tool | What it reads |
|---|---|
| `whoami` | who you are signed in as, and what you may do |
| `list_projects`, `get_project` | your projects, or one by slug |
| `list_domains` | a project's addresses: how far each of your own domains is, and the DNS records it still needs |
| `list_deployments`, `get_deployment` | deployments, and one with its events, build log and what it changes in who may do what |
| `list_roles` | a project's roles and how many people hold each; with organizations on, what each organization role may do, whether your code or the console says so, and which routes check it |
| `get_functions` | a project's [functions](/docs/build/functions): the live version, how each event handler does, the latest failures, the instances running, the processor time and memory they used on each of the last 7 days, and what they printed lately |
| `list_function_calls` | every [call](/docs/build/functions#every-call-one-by-one) of a project's functions in the last 24 hours, newest first: requests, messages, device events, jobs and schedules, how each ended, how long it took and why it failed |
| `get_function_call` | one of those calls: its tries, where the time went, who called, what the handler got and what it printed |
| `list_devices` | a project's devices, by text, state, type, organization or firmware: how many match, counted by each of those, and up to 500 of them at a time |
| `get_device` | one device: state, firmware, health, whether it sends too fast, the configuration it has and should have, and whether it answers Floor Connect |
| `device_logs`, `device_diagnostics` | a Linux device's own system logs, and a health check run on it now |
| `search_logs` | what your apps print, with each request and trigger |
| `alerts` | what is firing and what resolved in the last 24 hours, by rule |
| `list_releases` | firmware releases and how their rollouts go |
| `queues` | job queues: waiting, running and failed jobs |
| `database_tables`, `run_sql` | a project's own database: its tables, and one SQL statement in a read-only transaction. `run_sql` needs a connection that may look and change |
| `search_docs`, `read_doc` | these docs |

`alerts`, `queues`, `list_releases`, `list_deployments` and `search_logs` take a `project`; without one they go through each of your projects.

If you run Floor yourself, a super user's token also gets `query_metrics` (PromQL over Floor's metrics), `audit_log` (who changed what) and `backup_status` (whether the server's backups are off the server, how far back they go, and the last restore drills).

Tools that control a Linux device, through [Floor Connect](/docs/services/floor-connect):

| Tool | What it does |
|---|---|
| `device_exec` | runs one command, and answers its output, errors and exit code |
| `device_read_file`, `device_write_file` | read or replace a text file |
| `device_shell_open`, `device_shell`, `device_shell_close` | open a shell, type into it and read it, close it |
| `device_screenshot` | takes a picture of the device's screen and looks at it |

These need two things: a connection that may **Look and change**, and an owner's yes. A team owner gives it for each project in the console, under **Settings › Sign-in and access › AI tools can control devices**. It's off until then, and only a person signed in to the console can turn it on: a token can't. Everything done on a device is listed on its page, with the AI tool and the person it acted for.

Things worth asking once it's connected:

- "Which gateways are offline, and which organization do they belong to?"
- "Why did last night's deployment fail?"
- "Show me every request that answered 500 in the last hour, and find the bug in this repository."
- "Why do the functions of `shop` keep refusing events?"
- "Which requests to `shop` failed in the last hour, and what did they print?"
- "How far is the 1.4.2 rollout, and why did it pause?"
- "Which roles can open the gates, and did the last deploy change that?"
- "SL-GW-0142 keeps dropping off. Read its logs and tell me why."

Two tools cover the rest: `list_api` finds the endpoint, and `call_api` calls it (method, `/v1/…` path, JSON body) - the same API as the console, in the same shape as the [handlers reference](/docs/reference/handlers).

## Sign in

`/mcp` is for people with a Floor account. Without a working token it answers `401` with `WWW-Authenticate: Bearer resource_metadata="…/.well-known/oauth-protected-resource/mcp"`: that is how MCP clients find the sign-in.

### With OAuth (the tool opens a browser)

1. The tool registers itself at `/oauth/register` (dynamic client registration, RFC 7591; public client, PKCE) and opens `/oauth/authorize?…&resource=<your floor>/mcp` in your browser.
2. You sign in to the console, and a page asks what to allow. It shows the name the tool gave itself and where the answer goes: continue only if you started this. You choose:
   - which projects it reaches: all of them, or only some;
   - **Look only**, or **Look and change** (when the tool asked for `floor:write`);
   - how long it stays connected: 7, 30 or 90 days.
3. The tool gets an access token (`flp_…`) for your account, with that reach and that lifetime. It's listed under **AI tools** with every call it made in the last 30 days, and you can disconnect it there.

A team's owners can hold every AI tool to looking only, and get an email when someone connects one: both are under **AI tools**.

Use your Floor's own address (its `[server] public_url`) in the tool's config: the tool compares the resource it asked for with the one Floor names.

### With a personal access token

Make a token in the console (your menu, **Tokens, the CLI and AI tools**) or with the CLI:

```bash
floor tokens create "Claude Code on my laptop" --scope read --days 90
```

The secret (`flp_…`) is shown once. A `read` token may only `GET`/`HEAD`; a `write` token may do whatever you can, except manage people. Tokens can be limited to areas (deploy writes, logs, ...) and to projects:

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

### Claude and ChatGPT

In Claude (web, desktop or mobile), add a custom connector with the address `https://app.usefloor.dev/mcp`. In ChatGPT, make a connector with the same address and OAuth. Both open Floor's sign-in when you connect.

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

- Every request stands alone, so a restart of your Floor disconnects nobody.
- `/mcp` checks the `Host` header against the issuer's host (and localhost), against DNS rebinding.
- Answers longer than 100 kB are cut, and say so - ask for less with a `limit`.
- Many AI tools give up on an answer after 60 seconds. A command on a device may take up to 300, so for long work ask for a shell instead.
