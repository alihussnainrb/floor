import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { useConfirm } from '@/components/Confirm'
import { Titled } from '@/components/layout/Titled'
import { SecretOnce } from '@/components/SecretOnce'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { CopyBlock } from '@/components/CopyBlock'
import { Card, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type AccessToken, type NewAccessToken, type TokenArea, type TokenLevel, errorMessage } from '@/lib/api'
import { FLOOR_DOCS } from '@/lib/floor'
import { useAccessTokens, useCreateAccessToken, useMe, useProjects, useRevokeAccessToken, useSettings } from '@/lib/queries'
import { cn, formatDate, formatWhen } from '@/lib/utils'

type Tool = 'claude' | 'codex' | 'cursor' | 'vscode' | 'opencode' | 'gemini' | 'windsurf' | 'other'

const TOOLS: { id: Tool; label: string }[] = [
  { id: 'claude', label: 'Claude Code' },
  { id: 'codex', label: 'Codex' },
  { id: 'cursor', label: 'Cursor' },
  { id: 'vscode', label: 'VS Code' },
  { id: 'opencode', label: 'OpenCode' },
  { id: 'gemini', label: 'Gemini CLI' },
  { id: 'windsurf', label: 'Windsurf' },
  { id: 'other', label: 'Other' },
]

function setup(tool: Tool, url: string): { browser: string; browserNote: React.ReactNode; token: string } {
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

/**
 * Floor's MCP server. Super admins can sign an AI tool in from its browser flow; a customer
 * (no password for that sign-in) connects one with a token, which reaches only their team's projects.
 */
function ConnectCard({ endpoint, customer }: { endpoint: string; customer: boolean }) {
  const [tool, setTool] = useState<Tool>('claude')
  const url = `${endpoint}/mcp`
  const s = setup(tool, url)
  return (
    <Card>
      <CardHeader className="flex-wrap items-start gap-3">
        <div className="min-w-0 flex-[1_1_420px]">
          <CardTitle>Connect an AI tool</CardTitle>
          <CardDescription>
            Floor's MCP server lets an agent read {customer ? 'your projects’' : 'status,'} deployments, logs and devices, and (with a
            read-write token) change things the way you would. Everything it does is in the audit
            log under your name.
          </CardDescription>
        </div>
        <code className="rounded-md border border-input bg-background px-3 py-1.5 font-mono text-[13px] break-all text-heading">
          {url}
        </code>
      </CardHeader>
      <div className="flex flex-col gap-4 px-5 pb-5">
        <div role="group" aria-label="AI tool" className="inline-flex flex-wrap gap-1 self-start rounded-lg bg-muted p-[3px]">
          {TOOLS.map((t) => (
            <button
              key={t.id}
              type="button"
              aria-pressed={tool === t.id}
              onClick={() => setTool(t.id)}
              className={cn(
                'min-h-[34px] cursor-pointer rounded-md px-3.5 font-medium',
                tool === t.id ? 'bg-white font-medium text-heading shadow-[0_0_0_1px_var(--border)]' : 'text-subtle hover:text-heading',
              )}
            >
              {t.label}
            </button>
          ))}
        </div>
        <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,360px),1fr))]">
          {customer ? null : (
            <div className="flex flex-col gap-2">
              <div className="font-medium text-heading">
                Sign in with your browser <Badge tone="success">Recommended</Badge>
              </div>
              <CopyBlock text={s.browser} label="browser sign-in setup" />
              <p className="m-0 text-[14px] text-muted-foreground">
                {s.browserNote} Only super admins with a password can finish this sign-in; the token it gets shows up
                below.
              </p>
            </div>
          )}
          <div className="flex flex-col gap-2">
            <div className="font-medium text-heading">{customer ? 'With a token' : 'Or with a token'}</div>
            <CopyBlock text={s.token} label="token setup" />
            <p className="m-0 text-[14px] text-muted-foreground">
              Make a Look only token unless the agent should change things.{' '}
              <code className="font-mono">floor mcp config</code> prints this too.
            </p>
          </div>
        </div>
        <p className="m-0 text-[14px] text-muted-foreground">
          To check it works, ask the agent to call <code className="font-mono">whoami</code>. The full
          guide, client by client, is at{' '}
          <a
            className="font-medium text-primary hover:text-primary-hover"
            href={`${FLOOR_DOCS}/build/mcp`}
            target="_blank"
            rel="noreferrer"
          >
            Floor's docs
          </a>
          .
        </p>
      </div>
    </Card>
  )
}

const EXPIRY = [
  { value: '30', label: 'In 30 days' },
  { value: '90', label: 'In 90 days' },
  { value: '365', label: 'In a year' },
  { value: '', label: 'Never' },
]

type Areas = Partial<Record<TokenArea, TokenLevel>>

/** Floor's areas, as the API names them, with what each covers. */
const AREAS: { id: TokenArea; name: string; what: string; read: string; write: string }[] = [
  { id: 'packages', name: 'CLI releases', what: 'Publish the floor CLI’s releases (downloads need no token)', read: 'Read', write: 'Publish' },
  { id: 'deploys', name: 'Deploys', what: 'Releases, deployments, build variables, linked repos', read: 'Read', write: 'Read & write' },
  { id: 'data', name: 'Projects and data', what: 'Databases, cache, KV, files, queues, jobs, secrets, webhooks', read: 'Read', write: 'Read & write' },
  { id: 'devices', name: 'Devices and media', what: 'Devices, claim codes, firmware releases, cameras', read: 'Read', write: 'Read & write' },
  { id: 'messages', name: 'Messages', what: 'Email, SMS, push and their providers, templates, AI and OCR', read: 'Read', write: 'Read & write' },
  { id: 'watch', name: 'Watch', what: 'Logs, metrics, alerts, audit log', read: 'Read', write: 'Read & write' },
  { id: 'platform', name: 'Platform', what: 'People, projects, settings, gateway, backups', read: 'Read', write: 'Read & write' },
]

/** What a token is for: each fills in its reach. `everything` is every area at that level. */
type Kind = { id: string; name: string; what: string; everything?: TokenLevel; areas?: Areas }

const KINDS: Kind[] = [
  { id: 'publish', name: 'Publish CLI releases', what: 'A release script that uploads the floor CLI’s builds', areas: { packages: 'write' } },
  { id: 'deploy', name: 'Deploy from a script', what: 'Ship and roll back releases, and read their logs', areas: { deploys: 'write', watch: 'read' } },
  { id: 'look', name: 'Look only', what: 'An AI tool or a dashboard: reads everything, changes nothing', everything: 'read' },
  { id: 'everything', name: 'Everything', what: 'Can do whatever you can: deploy, roll back, approve devices', everything: 'write' },
  { id: 'custom', name: 'Custom', what: 'Pick an access level for each area' },
]

/** A row of choices drawn as one control; `value` is the pressed one. */
function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  size = 'md',
}: {
  label: string
  value: T
  options: { value: T; label: string }[]
  onChange: (v: T) => void
  size?: 'sm' | 'md'
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex shrink-0 flex-wrap gap-0.5 rounded-lg bg-muted p-[3px]">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          onClick={() => onChange(o.value)}
          className={cn(
            'cursor-pointer rounded-md px-2.5 font-medium',
            size === 'sm' ? 'min-h-7 text-[14px]' : 'min-h-8',
            value === o.value ? 'bg-white text-heading shadow-[0_0_0_1px_var(--border)]' : 'text-subtle hover:text-heading',
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

/** The reach a token was made with, as chips: `Packages · publish`, or `Everything · read`. */
function ReachChips({ scope, areas }: { scope: TokenLevel; areas: Areas | null }) {
  if (!areas) {
    return (
      <Badge tone={scope === 'write' ? 'danger' : 'info'}>
        Everything · {scope === 'write' ? 'read & write' : 'read'}
      </Badge>
    )
  }
  return (
    <>
      {AREAS.filter((a) => areas[a.id]).map((a) => {
        const level = areas[a.id] as TokenLevel
        const word = a.id === 'packages' ? (level === 'write' ? 'publish' : 'read') : level
        return (
          <Badge key={a.id} tone={level === 'write' ? 'warning' : 'info'}>
            {a.name} · {word}
          </Badge>
        )
      })}
    </>
  )
}

function NewTokenDialog({
  open,
  onOpenChange,
  customer,
}: {
  open: boolean
  onOpenChange: (o: boolean) => void
  /** A customer's token: no CLI releases (they're Floor's), and only their team's projects. */
  customer: boolean
}) {
  const create = useCreateAccessToken()
  const kinds = customer ? KINDS.filter((k) => k.id !== 'publish') : KINDS
  const areaList = customer
    ? AREAS.filter((a) => a.id !== 'packages').map((a) =>
        a.id === 'platform' ? { ...a, what: 'Your team, and making projects' } : a,
      )
    : AREAS
  const projects = useProjects()
  const [name, setName] = useState('')
  const [kind, setKind] = useState('look')
  const [custom, setCustom] = useState<Areas>({})
  const [onlySome, setOnlySome] = useState(false)
  const [picked, setPicked] = useState<string[]>([])
  const [days, setDays] = useState('90')
  const [made, setMade] = useState<NewAccessToken | null>(null)
  const [error, setError] = useState<string | null>(null)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setKind('look')
      setCustom({})
      setOnlySome(false)
      setPicked([])
      setDays('90')
      setMade(null)
      setError(null)
    }
  }

  const chosen = kinds.find((k) => k.id === kind) ?? kinds[0]
  const everything = chosen.everything ?? null
  const areas: Areas | null = everything ? null : kind === 'custom' ? custom : (chosen.areas ?? {})
  const onlyPackages = !!areas && Object.keys(areas).length > 0 && Object.keys(areas).every((a) => a === 'packages')
  const empty = !!areas && Object.keys(areas).length === 0

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!name.trim()) {
      setError('Name it after what it’s for.')
      return
    }
    if (empty) {
      setError('Give it at least one area.')
      return
    }
    if (onlySome && !onlyPackages && picked.length === 0) {
      setError('Pick at least one project, or let it reach all of them.')
      return
    }
    setError(null)
    try {
      setMade(
        await create.mutateAsync({
          name: name.trim(),
          scope: everything ?? 'read',
          areas,
          projects: onlySome && !onlyPackages ? picked : null,
          expires_in_days: days ? Number(days) : null,
        }),
      )
    } catch (err) {
      setError(errorMessage(err))
    }
  }

  const setLevel = (area: TokenArea, level: TokenLevel | 'none') =>
    setCustom((c) => {
      const next = { ...c }
      if (level === 'none') delete next[area]
      else next[area] = level
      return next
    })

  return (
    // While the new token shows, only Done (or the close button) closes: a stray Esc or click
    // outside would lose a secret Floor can't show again.
    <Dialog open={open} onOpenChange={close} dismissible={!made}>
      <DialogContent className="max-w-[760px]">
        <DialogHeader>
          <DialogTitle>{made ? 'Copy your token' : 'New access token'}</DialogTitle>
          <DialogDescription>
            {made ? made.token.name : 'What’s it for? Floor gives it only what that needs.'}
          </DialogDescription>
        </DialogHeader>
        {made ? (
          <>
            <div className="flex flex-wrap gap-1.5">
              <ReachChips scope={made.token.scope} areas={made.token.areas} />
              {made.token.projects ? <Badge tone="neutral">Only {made.token.projects.join(', ')}</Badge> : null}
            </div>
            <SecretOnce secret={made.secret} note="This is the only time it's shown. Floor keeps only a hash." />
            <DialogFooter>
              <Button onClick={() => close(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <div
              role="radiogroup"
              aria-label="What it's for"
              className="grid gap-2 [grid-template-columns:repeat(auto-fit,minmax(min(100%,200px),1fr))]"
            >
              {kinds.map((k) => (
                <button
                  key={k.id}
                  type="button"
                  role="radio"
                  aria-checked={kind === k.id}
                  onClick={() => setKind(k.id)}
                  className={cn(
                    'flex cursor-pointer flex-col gap-1 rounded-lg px-3 py-2.5 text-left',
                    kind === k.id ? 'border-2 border-brand bg-accent/50' : 'border border-input bg-white hover:border-subtle',
                  )}
                >
                  <span className="font-medium text-heading">{k.name}</span>
                  <span className="text-[14px] text-subtle">{k.what}</span>
                </button>
              ))}
            </div>

            {kind === 'custom' ? (
              <div className="flex flex-col rounded-lg border border-border">
                {areaList.map((a, i) => (
                  <div
                    key={a.id}
                    className={cn('flex flex-wrap items-center gap-x-4 gap-y-2 px-3 py-2.5', i > 0 && 'border-t border-border')}
                  >
                    <div className="min-w-0 flex-[1_1_220px]">
                      <div className="font-medium text-heading">{a.name}</div>
                      <div className="text-[14px] text-subtle">{a.what}</div>
                    </div>
                    <Segmented
                      size="sm"
                      label={a.name}
                      value={custom[a.id] ?? 'none'}
                      onChange={(v) => setLevel(a.id, v)}
                      options={[
                        { value: 'none', label: 'No access' },
                        { value: 'read', label: a.read },
                        { value: 'write', label: a.write },
                      ]}
                    />
                  </div>
                ))}
              </div>
            ) : (
              <div className="flex flex-col gap-2 rounded-lg border border-border px-3.5 py-3">
                <span className="font-medium text-heading">It can</span>
                <div className="flex flex-wrap gap-1.5">
                  <ReachChips scope={everything ?? 'read'} areas={areas} />
                </div>
                <p className="m-0 text-[14px] text-subtle">
                  {everything
                    ? 'Every area. Like every token, it can’t change people, sign-in or tokens: that takes the console.'
                    : 'Nothing else. '}
                  {everything ? null : (
                    <button
                      type="button"
                      onClick={() => {
                        setCustom(areas ?? {})
                        setKind('custom')
                      }}
                      className="cursor-pointer font-medium text-brand underline-offset-2 hover:underline"
                    >
                      Change areas
                    </button>
                  )}
                </p>
              </div>
            )}

            <div className="flex flex-col gap-2">
              <div className="flex flex-wrap items-center gap-3">
                <span className="font-medium text-heading">Projects</span>
                {onlyPackages ? (
                  <span className="text-[14px] text-subtle">None to pick: the CLI’s releases are Floor’s, not a project’s.</span>
                ) : (
                  <Segmented
                    label="Projects"
                    value={onlySome ? 'some' : 'all'}
                    onChange={(v) => setOnlySome(v === 'some')}
                    options={[
                      { value: 'all', label: 'All' },
                      { value: 'some', label: 'Only some' },
                    ]}
                  />
                )}
              </div>
              {onlySome && !onlyPackages ? (
                <div role="group" aria-label="Which projects" className="flex flex-wrap gap-1.5">
                  {(projects.data ?? []).map((p) => {
                    const on = picked.includes(p.slug)
                    return (
                      <button
                        key={p.slug}
                        type="button"
                        aria-pressed={on}
                        onClick={() => setPicked((x) => (on ? x.filter((s) => s !== p.slug) : [...x, p.slug]))}
                        className={cn(
                          'min-h-8 cursor-pointer rounded-full border px-3 text-[14px] font-medium',
                          on ? 'border-brand bg-accent text-accent-foreground' : 'border-input bg-white text-subtle hover:text-heading',
                        )}
                      >
                        {p.slug}
                      </button>
                    )
                  })}
                  {projects.data?.length === 0 ? <span className="text-[14px] text-subtle">No projects yet.</span> : null}
                </div>
              ) : null}
              {onlySome && !onlyPackages ? (
                <p className="m-0 text-[14px] text-subtle">
                  Routes that aren’t one project’s (Watch, the device list) are then out of its reach.
                </p>
              ) : null}
            </div>

            <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,240px),1fr))]">
              <Field label="Name" htmlFor="tok-name" hint="So you know which one to revoke later." error={error}>
                <Input
                  id="tok-name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder={kind === 'publish' ? 'CLI release script' : 'Claude Code on my laptop'}
                  maxLength={80}
                />
              </Field>
              <div className="flex flex-col gap-1.5">
                <span id="tok-exp-label" className="font-medium text-heading">
                  Expires
                </span>
                <Select aria-label="Expires" value={days} onValueChange={setDays} options={EXPIRY} />
              </div>
            </div>
            <DialogFooter>
              <Button variant="secondary" onClick={() => close(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={create.isPending}>
                {create.isPending ? 'Making…' : 'Make token'}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  )
}

function TokenRow({ t, showOwner, now }: { t: AccessToken; showOwner: boolean; now: number }) {
  const revoke = useRevokeAccessToken()
  const confirm = useConfirm()
  const fromSignIn = t.name.includes('(signed in ')
  const fromCli = t.name.startsWith('floor CLI on ')
  const gone = !!t.revoked_at || (!!t.expires_at && new Date(t.expires_at).getTime() < now)
  return (
    <TableRow className={gone ? 'text-muted-foreground' : undefined}>
      <TableCell>
        <div className="flex items-center gap-2.5">
          <span
            aria-hidden="true"
            className={cn(
              'flex size-[26px] shrink-0 items-center justify-center rounded-md text-[13px] font-medium',
              fromSignIn ? 'bg-[#F4EBFF] text-[#6941C6]' : 'bg-accent text-accent-foreground',
            )}
          >
            {fromSignIn ? 'AI' : fromCli ? '>_' : 'T'}
          </span>
          <div className="min-w-0">
            <div className={cn('font-medium break-words', gone ? '' : 'text-heading')}>{t.name}</div>
            <div className="font-mono text-xs text-muted-foreground">
              {t.prefix} · {fromSignIn ? 'from a browser sign-in' : fromCli ? 'from floor login' : 'made by hand'}
              {showOwner ? ` · ${t.email}` : ''}
            </div>
          </div>
        </div>
      </TableCell>
      <TableCell>
        <div className="flex flex-wrap gap-1.5">
          <ReachChips scope={t.scope} areas={t.areas} />
        </div>
        {t.projects ? <div className="mt-1 text-[13px] text-subtle">Only {t.projects.join(', ')}</div> : null}
      </TableCell>
      <TableCell className="text-subtle">{t.last_used_at ? formatWhen(t.last_used_at) : 'never'}</TableCell>
      <TableCell className="text-subtle">{t.expires_at ? formatDate(t.expires_at) : 'never'}</TableCell>
      <TableCell data-actions className="text-right">
        {t.revoked_at ? (
          <span className="font-medium">Revoked {formatDate(t.revoked_at)}</span>
        ) : gone ? (
          <span className="font-medium">Expired</span>
        ) : (
          <Button
            size="sm"
            variant="danger-outline"
            aria-label={`Revoke ${t.name}`}
            onClick={() =>
              confirm({
                title: `Revoke ${t.name}?`,
                description: `Anything using it (${t.prefix}) stops working at once. This can't be undone; make a new token if it's still needed.`,
                confirmLabel: 'Revoke token',
                onConfirm: () => revoke.mutateAsync(t.id),
              })
            }
          >
            Revoke
          </Button>
        )}
      </TableCell>
    </TableRow>
  )
}

/** Whether the signed-in person is a customer (their team's projects only). */
function useCustomer() {
  const me = useMe()
  return me.data?.kind === 'user' && me.data.user.customer && !me.data.user.operator
}

/** The page, titled for who's reading: customers have no AI tools here yet. */
export function TokensPage() {
  const customer = useCustomer()
  return (
    <Titled title={customer ? 'Tokens, the CLI and AI tools' : 'Tokens and AI tools'}>
      <TokensTab />
    </Titled>
  )
}

/** `floor login`: the browser sign-in, for everyone. */
function CliCard({ endpoint }: { endpoint: string }) {
  return (
    <Card>
      <CardHeader className="flex-col items-start gap-1">
        <CardTitle>Sign in the floor CLI</CardTitle>
        <CardDescription>
          Run this in a terminal. It shows a code and opens this console, where you type the code and approve. The CLI
          then gets a token of its own, listed below, that lasts 90 days.
        </CardDescription>
      </CardHeader>
      <div className="flex flex-col gap-2 px-5 pb-5">
        <CopyBlock text={`floor login --endpoint ${endpoint}`} label="the login command" />
        <p className="m-0 text-[14px] text-subtle">
          No browser on that machine (CI, a server)? Make a token below and pipe it in:{' '}
          <code className="font-mono text-[13px]">floor login --with-token &lt; token.txt</code>
        </p>
      </div>
    </Card>
  )
}

export function TokensTab() {
  const me = useMe()
  const customer = useCustomer()
  const settings = useSettings(!customer)
  const isUser = me.data?.kind === 'user'
  const [mine, setMine] = useState(true)
  const tokens = useAccessTokens(isUser ? mine || customer : false)
  const [creating, setCreating] = useState(false)
  const [now] = useState(() => Date.now())
  const endpoint = ((!customer && settings.data?.public_url) || window.location.origin).replace(/\/$/, '')

  return (
    <div className="flex flex-col gap-5">
      <CliCard endpoint={endpoint} />
      <ConnectCard endpoint={endpoint} customer={customer} />
      <Card>
        <CardHeader className="flex-wrap items-center justify-between gap-3">
          <div>
            <CardTitle>Access tokens</CardTitle>
            <CardDescription>
              {customer
                ? 'For scripts and CI. They act as you, only in the areas and projects they list, and never beyond your team’s projects. Revoke a lost or leaked one here; it stops at once.'
                : 'They act as whoever made them, only in the areas and projects they list. Revoke a lost or leaked one here; it stops at once.'}
            </CardDescription>
          </div>
          <div className="flex flex-wrap items-center gap-2.5">
            {isUser && !customer ? (
              <div role="group" aria-label="Whose tokens" className="inline-flex gap-1 rounded-lg bg-muted p-[3px]">
                {[
                  [true, 'Mine'],
                  [false, 'Everyone’s'],
                ].map(([v, label]) => (
                  <button
                    key={String(v)}
                    type="button"
                    aria-pressed={mine === v}
                    onClick={() => setMine(v as boolean)}
                    className={cn(
                      'min-h-8 cursor-pointer rounded-md px-3 font-medium',
                      mine === v ? 'bg-white font-medium text-heading shadow-[0_0_0_1px_var(--border)]' : 'text-subtle hover:text-heading',
                    )}
                  >
                    {label as string}
                  </button>
                ))}
              </div>
            ) : null}
            <Button onClick={() => setCreating(true)} disabled={!isUser} aria-describedby={isUser ? undefined : 'tok-why'}>
              <PlusIcon className="size-4" aria-hidden="true" />
              New token
            </Button>
          </div>
        </CardHeader>
        {!isUser && me.data ? (
          <p id="tok-why" className="m-0 px-5 pb-3 text-[14px] text-muted-foreground">
            Tokens act as the person who made them: sign in with your own account to make one. The admin token belongs to no one.
          </p>
        ) : null}
        {tokens.isPending ? (
          <p className="m-0 px-5 pb-5 text-muted-foreground">Loading…</p>
        ) : tokens.error ? (
          <div className="px-5 pb-5">
            <Alert tone="danger">{errorMessage(tokens.error)}</Alert>
          </div>
        ) : tokens.data.length === 0 ? (
          <p className="m-0 px-5 pb-5 text-muted-foreground">
            {customer
              ? 'You have no tokens yet. Run floor login, or make one for a script.'
              : mine && isUser
              ? 'You have no tokens yet. Make one for a script, or sign an AI tool in with its browser flow.'
              : 'No one has made a token yet.'}
          </p>
        ) : (
          <Table stackBelow={560}>
            <TableHeader>
              <TableRow>
                <TableHead>Token</TableHead>
                <TableHead>Can reach</TableHead>
                <TableHead>Last used</TableHead>
                <TableHead>Expires</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {tokens.data.map((t) => (
                <TokenRow key={t.id} t={t} showOwner={!customer && (!mine || !isUser)} now={now} />
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      <NewTokenDialog open={creating} onOpenChange={setCreating} customer={customer} />
    </div>
  )
}
