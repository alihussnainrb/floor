import type * as React from 'react'

// How each AI tool is given Floor's MCP server: the setup it takes, by signing in with a browser
// (what Floor recommends) or with an access token.

export type Tool = 'claude' | 'codex' | 'cursor' | 'vscode' | 'opencode' | 'gemini' | 'windsurf' | 'other'

export const TOOLS: { id: Tool; label: string }[] = [
  { id: 'claude', label: 'Claude Code' },
  { id: 'codex', label: 'Codex' },
  { id: 'cursor', label: 'Cursor' },
  { id: 'vscode', label: 'VS Code' },
  { id: 'opencode', label: 'OpenCode' },
  { id: 'gemini', label: 'Gemini CLI' },
  { id: 'windsurf', label: 'Windsurf' },
  { id: 'other', label: 'Other' },
]

export function setup(tool: Tool, url: string): { browser: string; browserNote: React.ReactNode; token: string } {
  switch (tool) {
    case 'claude':
      return {
        browser: `claude mcp add --transport http floor ${url}`,
        browserNote: (
          <>
            Then run <code className="font-mono">/mcp</code> in Claude Code and choose Authenticate.
          </>
        ),
        token: `claude mcp add --transport http floor ${url} \\\n  --header "Authorization: Bearer $FLOOR_TOKEN"`,
      }
    case 'codex':
      return {
        browser: `# ~/.codex/config.toml\n[mcp_servers.floor]\nurl = "${url}"`,
        browserNote: (
          <>
            Then run <code className="font-mono">codex mcp login floor</code>.
          </>
        ),
        token: `# ~/.codex/config.toml\n[mcp_servers.floor]\nurl = "${url}"\nbearer_token_env_var = "FLOOR_TOKEN"`,
      }
    case 'cursor':
      return {
        browser: `// ~/.cursor/mcp.json\n{ "mcpServers": { "floor": { "url": "${url}" } } }`,
        browserNote: 'Cursor opens the sign-in when it first connects.',
        token: `// ~/.cursor/mcp.json\n{ "mcpServers": { "floor": { "url": "${url}",\n  "headers": { "Authorization": "Bearer \${env:FLOOR_TOKEN}" } } } }`,
      }
    case 'vscode':
      return {
        browser: `// .vscode/mcp.json\n{ "servers": { "floor": { "type": "http", "url": "${url}" } } }`,
        browserNote: 'VS Code asks you to sign in when the server starts.',
        token: `// .vscode/mcp.json\n{ "servers": { "floor": { "type": "http", "url": "${url}",\n  "headers": { "Authorization": "Bearer \${env:FLOOR_TOKEN}" } } } }`,
      }
    case 'opencode':
      return {
        browser: `// opencode.json\n{ "mcp": { "floor": { "type": "remote", "url": "${url}", "enabled": true } } }`,
        browserNote: (
          <>
            Then run <code className="font-mono">opencode mcp auth floor</code>.
          </>
        ),
        token: `// opencode.json\n{ "mcp": { "floor": { "type": "remote", "url": "${url}", "enabled": true,\n  "headers": { "Authorization": "Bearer \${env:FLOOR_TOKEN}" } } } }`,
      }
    case 'gemini':
      return {
        browser: `// ~/.gemini/settings.json\n{ "mcpServers": { "floor": { "httpUrl": "${url}" } } }`,
        browserNote: (
          <>
            Then run <code className="font-mono">/mcp auth floor</code> in Gemini CLI.
          </>
        ),
        token: `// ~/.gemini/settings.json\n{ "mcpServers": { "floor": { "httpUrl": "${url}",\n  "headers": { "Authorization": "Bearer \${env:FLOOR_TOKEN}" } } } }`,
      }
    case 'windsurf':
      return {
        browser: `// ~/.codeium/windsurf/mcp_config.json\n{ "mcpServers": { "floor": {\n  "command": "npx", "args": ["-y", "mcp-remote", "${url}"] } } }`,
        browserNote: 'Windsurf has no remote HTTP MCP of its own: mcp-remote bridges it.',
        token: `// ~/.codeium/windsurf/mcp_config.json\n{ "mcpServers": { "floor": {\n  "command": "npx", "args": ["-y", "mcp-remote", "${url}",\n    "--header", "Authorization: Bearer \${FLOOR_TOKEN}"] } } }`,
      }
    case 'other':
      return {
        browser: `Streamable HTTP: ${url}`,
        browserNote: 'Clients that support MCP OAuth find the sign-in from the 401 (protected-resource metadata).',
        token: `Authorization: Bearer <token>`,
      }
  }
}
