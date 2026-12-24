import { useQuery } from '@tanstack/react-query'
import {
  CameraIcon,
  CheckIcon,
  ChevronRightIcon,
  CopyIcon,
  FileTextIcon,
  HeartPulseIcon,
  type LucideIcon,
  MonitorIcon,
  PencilIcon,
  ScrollTextIcon,
  SquareTerminalIcon,
  TerminalIcon,
  UserIcon,
} from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { AiToolLogo, aiBrand, aiToolName } from '@/components/brand/AiToolLogos'
import { useConnectInfo } from '@/components/devices/ConnectFrame'
import { LoadError } from '@/components/layout/LoadError'
import { RailRow, RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardDescription, CardTitle } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { SkeletonRows } from '@/components/ui/skeleton'
import { api, type ConnectSession, type Device } from '@/lib/api'
import { paths } from '@/lib/paths'
import { cn, formatDateTime, formatDuration, formatWhen } from '@/lib/utils'

type Kind = ConnectSession['kind']

const ICONS: Record<Kind, LucideIcon> = {
  shell: SquareTerminalIcon,
  command: TerminalIcon,
  logs: ScrollTextIcon,
  check: HeartPulseIcon,
  read: FileTextIcon,
  write: PencilIcon,
  screen: MonitorIcon,
  screenshot: CameraIcon,
}

const FILTERS: Record<string, { label: string; kinds: Kind[] }> = {
  shells: { label: 'Shells', kinds: ['shell'] },
  commands: { label: 'Commands', kinds: ['command'] },
  files: { label: 'Files', kinds: ['read', 'write'] },
  screen: { label: 'Screen', kinds: ['screen', 'screenshot'] },
  looks: { label: 'Logs and health checks', kinds: ['logs', 'check'] },
}

/** How many Floor sends, and how many show before "Show all". */
const ASKED = 100
const SHOWN = 8

function bytes(n: number) {
  return n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1024 / 1024).toFixed(1)} MB`
}

/** How long it took: tenths of a second for something quick. */
function took(c: ConnectSession) {
  if (!c.connected_at || !c.ended_at) return null
  const secs = Math.max(0, (Date.parse(c.ended_at) - Date.parse(c.connected_at)) / 1000)
  return secs < 10 ? `${Math.max(secs, 0.1).toFixed(1)} s` : formatDuration(secs)
}

/** Open until someone leaves, unlike the rest. */
const live = (c: ConnectSession) => c.kind === 'shell' || c.kind === 'screen'

const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1)

/** How it ended in a word or two, and the reason when that isn't enough. */
function result(c: ConnectSession): { tone: 'success' | 'warning' | 'danger' | 'info' | 'neutral'; word: string; why?: string } {
  const reason = c.end_reason ?? 'it ended'
  if (!c.ended_at) {
    if (!c.connected_at) return { tone: 'neutral', word: 'Waiting for it' }
    return { tone: 'info', word: live(c) ? 'Open now' : 'Running' }
  }
  if (!c.connected_at) return { tone: 'neutral', word: reason.includes("didn't answer") ? "Didn't answer" : "Didn't start", why: reason.includes("didn't answer") ? undefined : reason }
  if (live(c)) {
    if (reason === 'the device went away') return { tone: 'warning', word: 'Cut off', why: reason }
    const plain = ['the shell exited', 'the terminal was closed', 'the person closed it', 'it was closed'].includes(reason)
    // A screen that failed says so at once.
    if (c.kind === 'screen' && !c.bytes_out) return { tone: 'danger', word: "Couldn't show", why: plain ? undefined : reason }
    return { tone: 'neutral', word: 'Ended', why: plain ? undefined : reason }
  }
  const late = /longer than (\d+) seconds/.exec(reason)
  if (late) return { tone: 'warning', word: `Timed out at ${formatDuration(Number(late[1]))}` }
  if (reason.startsWith("the device couldn't run it")) return { tone: 'danger', word: "Didn't run", why: reason.replace(/^[^:]*:\s*/, '') }
  if (c.exit_code === null) return { tone: 'warning', word: 'Stopped', why: reason }
  if (c.kind === 'command' || c.kind === 'logs') {
    if (c.exit_code !== 0) return { tone: 'danger', word: `Exit ${c.exit_code}` }
    return c.kind === 'logs' ? { tone: 'neutral', word: 'Read' } : { tone: 'success', word: 'Exit 0' }
  }
  if (c.kind === 'screenshot') return c.exit_code === 0 ? { tone: 'neutral', word: 'Taken' } : { tone: 'danger', word: "Couldn't take" }
  if (c.kind === 'check') return { tone: 'neutral', word: 'Done' }
  if (c.exit_code !== 0) return { tone: 'danger', word: c.kind === 'read' ? "Couldn't read" : "Couldn't write" }
  return c.kind === 'read' ? { tone: 'neutral', word: 'Read' } : { tone: 'success', word: 'Written' }
}

function title(c: ConnectSession): React.ReactNode {
  const failed = !!c.ended_at && c.exit_code !== 0
  const path = <span className="font-mono text-[13px]">{c.what}</span>
  switch (c.kind) {
    case 'shell':
      return 'Opened a shell'
    case 'screen':
      return 'Watched the screen'
    case 'screenshot':
      return failed ? 'Tried to take a screenshot' : 'Took a screenshot'
    case 'command':
      return path
    case 'check':
      return 'Ran the health check'
    case 'logs':
      return c.what ? <>Read the logs of {path}</> : 'Read system logs'
    case 'read':
      return <>{failed ? 'Tried to read' : 'Read a file'} {path}</>
    case 'write':
      return <>{failed ? 'Tried to change' : 'Changed a file'} {path}</>
  }
}

function size(c: ConnectSession) {
  if (!c.connected_at) return null
  if (live(c)) return `${bytes(c.bytes_in)} in, ${bytes(c.bytes_out)} out`
  if (c.exit_code !== 0) return null
  if (c.kind === 'read' || c.kind === 'screenshot') return bytes(c.bytes_out)
  if (c.kind === 'write') return bytes(c.bytes_in)
  return null
}

/** The person, or the AI tool and who it did it for. */
function Who({ c }: { c: ConnectSession }) {
  const person = c.actor.split('@')[0]
  const brand = c.ai_tool ? aiBrand(c.ai_tool) : null
  return (
    <>
      {brand ? <AiToolLogo brand={brand} className="size-3.5" /> : c.ai_tool ? <TerminalIcon className="size-3.5 shrink-0" aria-hidden="true" /> : <UserIcon className="size-3.5 shrink-0" aria-hidden="true" />}
      <span className="truncate">{c.ai_tool ? `${aiToolName(c.ai_tool)}, for ${person}` : person}</span>
    </>
  )
}

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex min-w-[120px] flex-col">
      <dt className="text-[13px] text-muted-foreground">{label}</dt>
      <dd className="m-0 text-[14px] text-foreground tabular-nums">{children}</dd>
    </div>
  )
}

/** A command in full, to read or copy: a row shows only its first line. */
function CommandInFull({ c }: { c: ConnectSession }) {
  const [copied, setCopied] = useState(false)
  const text = c.what ?? ''
  const { word, why } = result(c)
  const time = took(c)
  return (
    <div className="flex flex-col gap-3 pr-4 pb-4 pl-[60px] max-sm:pl-4">
      <pre className="m-0 max-h-72 overflow-auto rounded-lg bg-navy px-3.5 py-3 font-mono text-[12.5px] [overflow-wrap:anywhere] whitespace-pre-wrap text-white">{text}</pre>
      <dl className="m-0 flex flex-wrap gap-x-10 gap-y-3">
        <Fact label="Result">{time && c.exit_code !== null ? `${word} after ${time}` : word}</Fact>
        <Fact label="Printed">{c.bytes_out ? bytes(c.bytes_out) : 'Nothing'}</Fact>
        {c.bytes_in ? <Fact label="Given as input">{bytes(c.bytes_in)}</Fact> : null}
        <Fact label="Started">{formatDateTime(c.started_at)}</Fact>
      </dl>
      {why ? <p className="m-0 text-[13.5px] text-muted-foreground">{sentence(why)}.</p> : null}
      <Button
        variant="secondary"
        size="sm"
        className="self-start"
        onClick={async () => {
          try {
            await navigator.clipboard.writeText(text)
            setCopied(true)
            setTimeout(() => setCopied(false), 2000)
          } catch {
            // clipboard blocked: the text is selectable
          }
        }}
      >
        {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
        {copied ? 'Copied' : 'Copy command'}
      </Button>
    </div>
  )
}

function Row({ c }: { c: ConnectSession }) {
  const [open, setOpen] = useState(false)
  const Icon = ICONS[c.kind]
  const { tone, word, why } = result(c)
  const facts = [took(c), size(c), c.kind === 'command' ? null : why].filter(Boolean)
  const command = c.kind === 'command'
  const row = (
    <>
      <span aria-hidden="true" className="flex size-7 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground">
        <Icon className="size-4" />
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate text-heading">{open ? 'Ran a command' : title(c)}</span>
        <span className="flex min-w-0 items-center gap-1.5 text-[13px] text-muted-foreground">
          <Who c={c} />
          {facts.length ? <span className="min-w-0 shrink-[99] truncate @max-[520px]/pane:hidden">· {facts.join(' · ')}</span> : null}
        </span>
      </span>
      <span className="flex shrink-0 flex-col items-end gap-1">
        <Badge tone={tone}>{word}</Badge>
        <span className="text-[13px] text-muted-foreground tabular-nums">{formatWhen(c.started_at)}</span>
      </span>
      {command ? (
        <ChevronRightIcon aria-hidden="true" className={cn('size-4 shrink-0 self-center text-faint transition-transform motion-reduce:transition-none', open && 'rotate-90')} />
      ) : (
        <span aria-hidden="true" className="w-4 shrink-0 @max-[520px]/pane:hidden" />
      )}
    </>
  )
  return (
    <li className={cn(open && 'bg-inner')}>
      {command ? (
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          className="flex w-full cursor-pointer items-start gap-3 border-0 bg-transparent px-4 py-3 text-left hover:bg-active"
        >
          {row}
        </button>
      ) : (
        <div className="flex items-start gap-3 px-4 py-3">{row}</div>
      )}
      {open ? <CommandInFull c={c} /> : null}
    </li>
  )
}

/** What people and AI tools did on this device through Floor Connect, newest first. What a
 * command printed or a file held isn't kept. */
export function ConnectActivity({ device }: { device: Device }) {
  const [filter, setFilter] = useState('')
  const [all, setAll] = useState(false)
  const sessions = useQuery({
    queryKey: ['connect-sessions', device.project, device.hardware_id],
    queryFn: () => api.connectSessions(device.project, device.hardware_id, ASKED),
    refetchInterval: 15_000,
  })
  const every = sessions.data ?? []
  const list = filter ? every.filter((c) => FILTERS[filter].kinds.includes(c.kind)) : every
  return (
    <Card aria-labelledby="dd-connect" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3 border-b border-divider px-4 py-3">
        <div className="min-w-0 flex-[1_1_300px]">
          <CardTitle id="dd-connect">Floor Connect activity</CardTitle>
          {every.length ? (
            <CardDescription className="mt-0.5">What people and AI tools did on this device: shells, commands, files, the screen, logs and health checks. Output isn&apos;t kept.</CardDescription>
          ) : null}
        </div>
        {every.length ? (
          <Select
            aria-label="Which activity"
            pill
            value={filter}
            onValueChange={setFilter}
            options={[{ value: '', label: 'Everything' }, ...Object.entries(FILTERS).map(([value, f]) => ({ value, label: f.label }))]}
          />
        ) : null}
      </div>
      {sessions.isLoadingError ? (
        <LoadError error={sessions.error} what="the activity" />
      ) : sessions.isPending ? (
        <SkeletonRows rows={3} />
      ) : every.length === 0 ? (
        <div className="flex flex-col items-center gap-2 px-6 py-7 text-center">
          <span aria-hidden="true" className="grid size-10 place-items-center rounded-lg bg-muted text-muted-foreground">
            <SquareTerminalIcon className="size-5" />
          </span>
          <h3 className="m-0 mt-1 text-[14px] font-medium text-heading">Nothing has run here yet</h3>
          <p className="m-0 max-w-[420px] text-[14px] text-muted-foreground">
            Open a shell with Connect, run{' '}
            <span className="font-mono text-[13px]">
              floor connect {device.project}/{device.hardware_id}
            </span>
            , or ask an AI tool.
          </p>
        </div>
      ) : list.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">None of that yet.</p>
      ) : (
        <>
          <ul className="m-0 flex list-none flex-col divide-y divide-divider p-0">
            {(all ? list : list.slice(0, SHOWN)).map((c) => (
              <Row key={c.id} c={c} />
            ))}
          </ul>
          {list.length > SHOWN || every.length === ASKED ? (
            <div className="flex min-h-11 items-center justify-between gap-3 border-t border-divider px-4 py-2 text-[13px] text-muted-foreground">
              <span>{every.length === ASKED ? `From the last ${ASKED} things done on it` : null}</span>
              {list.length > SHOWN ? (
                <Button variant="ghost" size="sm" onClick={() => setAll(!all)}>
                  {all ? 'Show fewer' : `Show all ${list.length}`}
                </Button>
              ) : null}
            </div>
          ) : null}
        </>
      )}
    </Card>
  )
}

/** Whether Floor Connect works on this device, and what AI tools may do there. */
export function ConnectRail({ device }: { device: Device }) {
  const info = useConnectInfo(device)
  const i = info.data
  return (
    <RailSection title="Floor Connect" link={{ to: paths.access(device.project), label: 'Change' }}>
      <dl className="m-0">
        <RailRow label="This device">{!i ? '…' : !i.online ? 'Offline' : i.answers ? 'Answers' : "Doesn't answer"}</RailRow>
        {i?.answers ? <RailRow label="Screen">{i.screen ? 'Shown' : 'Not shown'}</RailRow> : null}
        <RailRow label="AI tools">{!i ? '…' : i.ai_tools ? 'May control it' : 'Only look'}</RailRow>
      </dl>
      <p className="m-0 mt-1 text-[13px] text-muted-foreground">
        {i?.online && !i.answers
          ? 'Its program doesn’t allow Floor Connect, or is built without it.'
          : 'The device’s program allows it and picks the user. The project decides whether AI tools may control it.'}
      </p>
    </RailSection>
  )
}
