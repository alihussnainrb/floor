import { useQuery } from '@tanstack/react-query'
import { CheckIcon, CircleAlertIcon, GlobeIcon, LockIcon, MonitorIcon, TerminalIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { useSearchParams } from 'react-router'

import { AiToolLogo, aiBrand } from '@/components/brand/AiToolLogos'
import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Select } from '@/components/ui/select'
import { type AiToolRequest, api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { paths } from '@/lib/paths'
import { cn } from '@/lib/utils'

const DAYS = [7, 30, 90]

/**
 * An AI tool's sign-in, on a page of its own (no console around it), as Supabase and Vercel do
 * it: the tool opened this page through Floor's OAuth; the person picks the projects it reaches,
 * look only or look and change, and how long it stays connected. Nothing happens until Allow.
 */
export function AiAllow() {
  const [params] = useSearchParams()
  const id = params.get('request') ?? ''
  const request = useQuery({ queryKey: ['ai-tools', 'request', id], queryFn: () => api.aiToolRequest(id), enabled: !!id, retry: false })
  const [answer, setAnswer] = useState<'allowed' | 'cancelled' | null>(null)

  return (
    <main className="flex min-h-screen flex-col">
      <header className="flex items-center justify-between border-b border-divider px-6 py-4">
        <FloorLogo height={24} />
        <span className="text-[13px] text-muted-foreground">{window.location.host}</span>
      </header>
      <div className="flex flex-1 flex-col items-center gap-5 px-4 py-10">
        <div className="flex w-full max-w-[520px] flex-col gap-6 rounded-xl border border-border bg-card p-7">
          {!id ? (
            <Gone text="This page opens from an AI tool's sign-in. Start it again from the tool." />
          ) : request.isPending ? (
            <p className="m-0 py-10 text-center text-subtle" role="status">
              Looking up the sign-in…
            </p>
          ) : request.error ? (
            <Gone text={errorMessage(request.error)} />
          ) : answer === 'cancelled' ? (
            <Done tone="neutral" title="Cancelled" text={`${request.data.client_name} gets no access. You can close this tab.`} />
          ) : answer === 'allowed' ? (
            <Done tone="success" title="Allowed" text={`Going back to ${request.data.client_name}…`} />
          ) : (
            <Form r={request.data} id={id} onAnswer={setAnswer} />
          )}
        </div>
        {request.data && !answer ? (
          <p className="m-0 max-w-[520px] text-center text-[13px] text-muted-foreground">
            Everything it does goes in {request.data.team ? `${request.data.team}'s` : "Floor's"} audit log under your name. Disconnect it any time from{' '}
            <a href={paths.aiTools} className="text-foreground hover:text-heading">
              AI tools
            </a>
            .
          </p>
        ) : null}
      </div>
    </main>
  )
}

/**
 * A super user's browser at an AI tool's sign-in: tools connect to an account in a team. Signing
 * out here leads to the console's sign-in and back to this request.
 */
export function AiAllowNeedsAccount() {
  const { signOut } = useAuth()
  return (
    <main className="flex min-h-screen flex-col items-center justify-center px-4 py-10">
      <div className="flex w-full max-w-[520px] flex-col items-center gap-4 rounded-xl border border-border bg-card p-7 text-center">
        <FloorMark size={56} tile />
        <h1 className="m-0 text-[22px] leading-tight font-medium text-heading">Sign in with your team's account</h1>
        <p className="m-0 max-w-[400px] text-[15px] text-subtle">
          You're signed in as a super user, and AI tools connect to an account in a team. Sign in with yours to go on connecting this one. That signs
          you out of the admin panel in this browser.
        </p>
        <Button size="lg" onClick={signOut}>
          Use my team's account
        </Button>
      </div>
    </main>
  )
}

function Form({ r, id, onAnswer }: { r: AiToolRequest; id: string; onAnswer: (a: 'allowed' | 'cancelled') => void }) {
  const { signOut } = useAuth()
  const [all, setAll] = useState(r.projects.length !== 1)
  const [picked, setPicked] = useState<string[]>(r.projects.length === 1 ? [r.projects[0].slug] : [])
  const canWrite = r.asked === 'write' && !r.look_only_rule
  const [access, setAccess] = useState<'read' | 'write'>(canWrite ? 'write' : 'read')
  const [days, setDays] = useState(30)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const brand = aiBrand(r.client_name, r.hosted)
  const loopback = !r.hosted
  // VS Code's page and Cursor's own link pass the answer to the app on this computer.
  const through = loopback && !['localhost', '127.0.0.1', '[::1]'].includes(r.return_host.replace(/:\d+$/, ''))
  const everything = r.team ? `All of ${r.team}'s projects` : 'Every project on this Floor'
  const ready = all || picked.length > 0

  async function allow() {
    setBusy(true)
    setError(null)
    try {
      const { redirect } = await api.allowAiTool(id, { projects: all ? null : picked, access, days })
      onAnswer('allowed')
      window.location.assign(redirect)
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
    }
  }

  async function cancel() {
    setBusy(true)
    try {
      await api.cancelAiTool(id)
    } catch {
      // Gone already: nothing was allowed either way.
    }
    onAnswer('cancelled')
  }

  return (
    <>
      <div className="flex flex-col items-center gap-4 text-center">
        <div className="flex items-center gap-3 text-muted-foreground" aria-hidden="true">
          <span className="flex size-14 items-center justify-center rounded-2xl border border-border bg-muted text-heading">
            {brand ? <AiToolLogo brand={brand} className="size-7" /> : <TerminalIcon className="size-6" />}
          </span>
          <span className="tracking-[0.3em]">···</span>
          <FloorMark size={56} tile />
        </div>
        <div className="flex flex-col gap-1.5">
          <h1 className="m-0 text-[22px] leading-tight font-medium text-heading [overflow-wrap:anywhere]">Allow {r.client_name} to use Floor as you?</h1>
          <p className="m-0 text-[15px] text-subtle">It asked to reach your projects through Floor's MCP server. It can only do what you allow here.</p>
        </div>
      </div>

      {!r.hosted && !brand ? (
        <Note icon={CircleAlertIcon}>
          Floor doesn't know <span className="font-mono text-heading">{r.client_name}</span>. Any program can call itself that: only allow it if you just
          started it yourself.
        </Note>
      ) : null}

      <div className="flex items-center gap-2.5 rounded-lg border border-border bg-muted px-3.5 py-2.5 text-[14px]">
        <span className="truncate text-heading">{r.signed_in_as}</span>
        {r.team ? <span className="truncate text-muted-foreground">· {r.team}</span> : null}
        <button type="button" onClick={signOut} className="ml-auto shrink-0 text-muted-foreground hover:text-heading">
          Not you?
        </button>
      </div>

      <fieldset className="m-0 flex flex-col gap-2.5 border-0 p-0">
        <legend className="mb-2.5 p-0 text-[13px] font-medium text-subtle">Projects it can reach</legend>
        <Choice checked={all} onSelect={() => setAll(true)} title={everything} text="Now and any you add later." />
        <Choice checked={!all} onSelect={() => setAll(false)} title="Only the ones I pick" disabled={r.projects.length === 0}>
          {!all ? (
            <ul className="m-0 mt-3 flex list-none flex-col gap-2 p-0">
              {r.projects.map((p) => (
                <li key={p.slug}>
                  <label className="flex cursor-pointer items-center gap-2.5 text-[14px] text-heading">
                    <Checkbox
                      checked={picked.includes(p.slug)}
                      onCheckedChange={(v) => setPicked((now) => (v ? [...now, p.slug] : now.filter((s) => s !== p.slug)))}
                    />
                    <ProjectAvatar slug={p.slug} size="sm" />
                    <span className="truncate">{p.name}</span>
                    <span className="ml-auto font-mono text-[12px] text-muted-foreground">{p.slug}</span>
                  </label>
                </li>
              ))}
            </ul>
          ) : null}
        </Choice>
      </fieldset>

      <fieldset className="m-0 flex flex-col gap-2.5 border-0 p-0">
        <legend className="mb-2.5 p-0 text-[13px] font-medium text-subtle">What it can do</legend>
        <Choice
          checked={access === 'read'}
          onSelect={() => setAccess('read')}
          title="Look only"
          badge={r.asked === 'read' ? 'Asked for' : undefined}
          text="Projects, deploys, logs, metrics, alerts and devices."
        />
        <Choice
          checked={access === 'write'}
          onSelect={() => setAccess('write')}
          disabled={!canWrite}
          title="Look and change"
          badge={r.asked === 'write' ? 'Asked for' : undefined}
          text={
            r.look_only_rule
              ? `${r.team ?? 'Your team'} holds AI tools to look only. An owner can change that under AI tools.`
              : r.asked === 'read'
                ? "It asked to look only, so it can't be given more."
                : 'Also deploy and roll back, change settings and send commands to devices, as you can in the console.'
          }
        />
        <p className="m-0 flex items-start gap-2 text-[13px] text-muted-foreground">
          <LockIcon className="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />
          Never: read secret values or delete a project. Those need you in the console.
        </p>
      </fieldset>

      <div className="flex items-center justify-between gap-4">
        <span className="text-[13px] font-medium text-subtle">Stays connected</span>
        <Select
          value={String(days)}
          onValueChange={(v) => setDays(Number(v))}
          options={DAYS.filter((d) => d <= r.max_days).map((d) => ({ value: String(d), label: `${d} days` }))}
          className="w-[160px]"
        />
      </div>

      <Note icon={loopback ? MonitorIcon : GlobeIcon}>
        {loopback ? (
          <>
            <span className="font-medium text-heading">
              Floor sends the answer to <span className="font-mono">{r.return_host}</span> {through ? 'and on to the app on this computer.' : 'on this computer.'}
            </span>{' '}
            Only allow this if you started it from {r.client_name} just now.
          </>
        ) : (
          <>
            <span className="font-medium text-heading">Floor sends the answer to {r.hosted}</span> at <span className="font-mono">{r.return_host}</span>.
            Address checked by Floor.
          </>
        )}
      </Note>

      {error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {error}
        </p>
      ) : null}

      <div className="flex justify-end gap-2.5">
        <Button variant="secondary" size="lg" onClick={cancel} disabled={busy}>
          Cancel
        </Button>
        <Button size="lg" onClick={allow} disabled={busy || !ready} data-agent-confirm="Let this AI tool use Floor as you">
          {busy ? 'One moment…' : 'Allow'}
        </Button>
      </div>
    </>
  )
}

function Choice({
  checked,
  onSelect,
  title,
  text,
  badge,
  disabled,
  children,
}: {
  checked: boolean
  onSelect: () => void
  title: string
  text?: string
  badge?: string
  disabled?: boolean
  children?: React.ReactNode
}) {
  return (
    <div
      className={cn('rounded-lg border px-4 py-3.5 transition-colors', checked ? 'border-brand/60 bg-brand/[0.04]' : 'border-border', disabled && 'opacity-60')}
    >
      <label className={cn('flex items-start gap-3', disabled ? 'cursor-not-allowed' : 'cursor-pointer')}>
        <input type="radio" checked={checked} disabled={disabled} onChange={onSelect} className="mt-1 size-4 shrink-0 accent-[var(--brand)]" />
        <span className="flex min-w-0 flex-col gap-0.5">
          <span className="flex items-center gap-2 text-[15px] font-medium text-heading">
            {title}
            {badge ? <span className="rounded-full border border-border px-2 py-px text-[12px] font-normal text-subtle">{badge}</span> : null}
          </span>
          {text ? <span className="text-[14px] text-subtle">{text}</span> : null}
        </span>
      </label>
      {children ? <div className="pl-7">{children}</div> : null}
    </div>
  )
}

function Note({ icon: Icon, children }: { icon: React.ComponentType<{ className?: string }>; children: React.ReactNode }) {
  return (
    <div className="flex items-start gap-3 rounded-lg border border-border bg-muted px-4 py-3 text-[14px] text-subtle">
      <span className="flex size-8 shrink-0 items-center justify-center rounded-md border border-border bg-card text-heading">
        <Icon className="size-4" />
      </span>
      <p className="m-0 min-w-0 [overflow-wrap:anywhere]">{children}</p>
    </div>
  )
}

function Gone({ text }: { text: string }) {
  return <Done tone="neutral" title="This sign-in isn't waiting" text={text} />
}

function Done({ tone, title, text }: { tone: 'success' | 'neutral'; title: string; text: string }) {
  return (
    <div className="flex flex-col items-center gap-4 py-4 text-center">
      <span
        className={
          tone === 'success'
            ? 'flex size-14 items-center justify-center rounded-full bg-success-bg text-success'
            : 'flex size-14 items-center justify-center rounded-full bg-muted text-heading'
        }
      >
        {tone === 'success' ? <CheckIcon className="size-7" aria-hidden="true" /> : <XIcon className="size-7" aria-hidden="true" />}
      </span>
      <h1 className="m-0 text-[22px] leading-tight font-medium text-heading">{title}</h1>
      <p className="m-0 max-w-[360px] text-[15px] text-subtle">{text}</p>
    </div>
  )
}
