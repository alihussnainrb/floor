import { CheckIcon, CopyIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { useConfirm } from '@/components/Confirm'
import { SecretOnce } from '@/components/SecretOnce'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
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
import { type AccessToken, type NewAccessToken, errorMessage } from '@/lib/api'
import { useAccessTokens, useCreateAccessToken, useMe, useRevokeAccessToken, useSettings } from '@/lib/queries'
import { cn, formatDate, formatWhen } from '@/lib/utils'

type Tool = 'claude' | 'codex' | 'cursor' | 'other'

const TOOLS: { id: Tool; label: string }[] = [
  { id: 'claude', label: 'Claude Code' },
  { id: 'codex', label: 'Codex' },
  { id: 'cursor', label: 'Cursor' },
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
    case 'other':
      return {
        browser: `Streamable HTTP: ${url}`,
        browserNote: 'Clients that support MCP OAuth find the sign-in from the 401 (protected-resource metadata).',
        token: `Authorization: Bearer <token>`,
      }
  }
}

function CopyBlock({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="relative">
      <pre className="m-0 rounded-lg bg-navy px-3.5 py-3 pr-20 font-mono text-[12.5px] break-all whitespace-pre-wrap text-white">
        {text}
      </pre>
      <button
        type="button"
        aria-label={`Copy: ${label}`}
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(text)
            setCopied(true)
            setTimeout(() => setCopied(false), 2000)
          } catch {
            // clipboard blocked: the text is selectable
          }
        }}
        className="absolute top-2 right-2 flex cursor-pointer items-center gap-1 rounded-md bg-white/10 px-2 py-1 text-xs font-semibold text-white hover:bg-white/20"
      >
        {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
        {copied ? 'Copied' : 'Copy'}
      </button>
    </div>
  )
}

function ConnectCard() {
  const settings = useSettings()
  const [tool, setTool] = useState<Tool>('claude')
  const base = (settings.data?.public_url ?? window.location.origin).replace(/\/$/, '')
  const url = `${base}/mcp`
  const s = setup(tool, url)
  return (
    <Card>
      <CardHeader className="flex-wrap items-start gap-3">
        <div className="min-w-0 flex-[1_1_420px]">
          <CardTitle>Connect an AI tool</CardTitle>
          <CardDescription>
            Floor's MCP server lets an agent read status, deployments, logs and devices, and (with a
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
                'min-h-[34px] cursor-pointer rounded-md px-3.5 font-semibold',
                tool === t.id ? 'bg-white font-bold text-heading shadow-sm' : 'text-subtle hover:text-heading',
              )}
            >
              {t.label}
            </button>
          ))}
        </div>
        <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(min(100%,360px),1fr))]">
          <div className="flex flex-col gap-2">
            <div className="font-bold text-heading">
              Sign in with your browser <Badge tone="success">Recommended</Badge>
            </div>
            <CopyBlock text={s.browser} label="browser sign-in setup" />
            <p className="m-0 text-[13px] text-muted-foreground">
              {s.browserNote} Only operators can finish Floor's sign-in; the token it gets shows up
              below.
            </p>
          </div>
          <div className="flex flex-col gap-2">
            <div className="font-bold text-heading">Or with a token</div>
            <CopyBlock text={s.token} label="token setup" />
            <p className="m-0 text-[13px] text-muted-foreground">
              Make a read-only token unless the agent should change things.{' '}
              <code className="font-mono">floor mcp config</code> prints this too.
            </p>
          </div>
        </div>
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

function NewTokenDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (o: boolean) => void }) {
  const create = useCreateAccessToken()
  const [name, setName] = useState('')
  const [scope, setScope] = useState<'read' | 'write'>('read')
  const [days, setDays] = useState('90')
  const [made, setMade] = useState<NewAccessToken | null>(null)
  const [error, setError] = useState<string | null>(null)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setScope('read')
      setDays('90')
      setMade(null)
      setError(null)
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!name.trim()) {
      setError('Name it after what it’s for.')
      return
    }
    setError(null)
    try {
      setMade(await create.mutateAsync({ name: name.trim(), scope, expires_in_days: days ? Number(days) : null }))
    } catch (err) {
      setError(errorMessage(err))
    }
  }

  const choice = (value: 'read' | 'write', title: string, body: string) => (
    <button
      type="button"
      role="radio"
      aria-checked={scope === value}
      onClick={() => setScope(value)}
      className={cn(
        'cursor-pointer rounded-lg px-3 py-2.5 text-left',
        scope === value ? 'border-2 border-brand bg-accent/50' : 'border border-input bg-white hover:border-subtle',
      )}
    >
      <div className="font-bold text-heading">{title}</div>
      <div className="text-[13px] text-subtle">{body}</div>
    </button>
  )

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent
        // While the new token shows, only Done (or the close button) closes: a stray Esc or
        // click outside would lose a secret Floor can't show again.
        onEscapeKeyDown={(e) => {
          if (made) e.preventDefault()
        }}
        onInteractOutside={(e) => {
          if (made) e.preventDefault()
        }}
      >
        <DialogHeader>
          <DialogTitle>{made ? 'Copy your token' : 'New access token'}</DialogTitle>
          <DialogDescription>
            {made
              ? `${made.token.name} · ${made.token.scope === 'write' ? 'read & write' : 'read only'}`
              : 'It acts as you. Give it to one script or tool, and revoke it here when it’s done.'}
          </DialogDescription>
        </DialogHeader>
        {made ? (
          <>
            <SecretOnce secret={made.secret} note="This is the only time it's shown. Floor keeps only a hash." />
            <DialogFooter>
              <Button onClick={() => close(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <Field label="Name" htmlFor="tok-name" hint="What it's for, so you know which one to revoke later." error={error}>
              <Input
                id="tok-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Claude Code on my laptop"
                maxLength={80}
                autoFocus
              />
            </Field>
            <div role="radiogroup" aria-label="Access" className="flex flex-col gap-2">
              <span className="font-semibold text-heading">Access</span>
              {choice('read', 'Read only', 'Can look at everything, change nothing. Right for most agents.')}
              {choice('write', 'Read & write', 'Can do whatever you can: deploy, roll back, approve devices.')}
            </div>
            <div className="flex flex-col gap-1.5">
              <span id="tok-exp-label" className="font-semibold text-heading">
                Expires
              </span>
              <Select aria-label="Expires" value={days} onValueChange={setDays} options={EXPIRY} />
            </div>
            <DialogFooter>
              <Button variant="secondary" onClick={() => close(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={create.isPending}>
                {create.isPending ? 'Creating…' : 'Create token'}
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
  const gone = !!t.revoked_at || (!!t.expires_at && new Date(t.expires_at).getTime() < now)
  return (
    <TableRow className={gone ? 'text-muted-foreground' : undefined}>
      <TableCell>
        <div className="flex items-center gap-2.5">
          <span
            aria-hidden="true"
            className={cn(
              'flex size-[26px] shrink-0 items-center justify-center rounded-md text-xs font-extrabold',
              fromSignIn ? 'bg-[#F4EBFF] text-[#6941C6]' : 'bg-accent text-accent-foreground',
            )}
          >
            {fromSignIn ? 'AI' : 'T'}
          </span>
          <div className="min-w-0">
            <div className={cn('font-semibold break-words', gone ? '' : 'text-heading')}>{t.name}</div>
            <div className="font-mono text-xs text-muted-foreground">
              {t.prefix} · {fromSignIn ? 'from a browser sign-in' : 'made by hand'}
              {showOwner ? ` · ${t.email}` : ''}
            </div>
          </div>
        </div>
      </TableCell>
      <TableCell>
        <Badge tone={t.scope === 'write' ? 'warning' : 'success'}>
          {t.scope === 'write' ? 'Read & write' : 'Read only'}
        </Badge>
      </TableCell>
      <TableCell className="text-subtle">{t.last_used_at ? formatWhen(t.last_used_at) : 'never'}</TableCell>
      <TableCell className="text-subtle">{t.expires_at ? formatDate(t.expires_at) : 'never'}</TableCell>
      <TableCell data-actions className="text-right">
        {t.revoked_at ? (
          <span className="font-semibold">Revoked {formatDate(t.revoked_at)}</span>
        ) : gone ? (
          <span className="font-semibold">Expired</span>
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

export function TokensTab() {
  const me = useMe()
  const isUser = me.data?.kind === 'user'
  const [mine, setMine] = useState(true)
  const tokens = useAccessTokens(isUser ? mine : false)
  const [creating, setCreating] = useState(false)
  const [now] = useState(() => Date.now())

  return (
    <div className="flex flex-col gap-5">
      <ConnectCard />
      <Card>
        <CardHeader className="flex-wrap items-center justify-between gap-3">
          <div>
            <CardTitle>Access tokens</CardTitle>
            <CardDescription>
              They act as the operator who made them. Revoke a lost or leaked one here; it stops at once.
            </CardDescription>
          </div>
          <div className="flex flex-wrap items-center gap-2.5">
            {isUser ? (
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
                      'min-h-8 cursor-pointer rounded-md px-3 font-semibold',
                      mine === v ? 'bg-white font-bold text-heading shadow-sm' : 'text-subtle hover:text-heading',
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
          <p id="tok-why" className="m-0 px-5 pb-3 text-[13px] text-muted-foreground">
            Tokens act as an operator: sign in with your own account to make one. The admin token belongs to no one.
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
            {mine && isUser
              ? 'You have no tokens yet. Make one for a script, or sign an AI tool in with its browser flow.'
              : 'No one has made a token yet.'}
          </p>
        ) : (
          <Table stackBelow={560}>
            <TableHeader>
              <TableRow>
                <TableHead>Token</TableHead>
                <TableHead>Access</TableHead>
                <TableHead>Last used</TableHead>
                <TableHead>Expires</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {tokens.data.map((t) => (
                <TokenRow key={t.id} t={t} showOwner={!mine || !isUser} now={now} />
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      <NewTokenDialog open={creating} onOpenChange={setCreating} />
    </div>
  )
}
