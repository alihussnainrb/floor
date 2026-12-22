import type { DeploymentDetail } from '@/lib/api'
import { hostOf } from '@/components/deploys/shared'

export interface DeployStep {
  text: string
  /** Set in mono after the text: a command, a path. */
  code?: string
  state: 'done' | 'now' | 'failed' | 'next'
  secs?: number
  /** Why it failed. */
  note?: string
}

interface Shape {
  /** The line that says it's finished, or (`starts`) that it began. */
  ends: RegExp
  starts?: RegExp
  text: { done: string; now: string; next: string }
  code?: (line: string) => string | undefined
  /** Only listed once the log mentions it: not every deploy has it. */
  optional?: boolean
}

const RELEASE: Shape = {
  ends: /^From release |^Promoted from /,
  text: { done: 'Received the release', now: 'Receiving the release', next: 'Receive the release' },
  optional: true,
}

const SITE: Shape[] = [
  RELEASE,
  { ends: /^Stored \d+ files/, text: { done: 'Stored the files', now: 'Storing the files', next: 'Store the files' } },
]

const APP: Shape[] = [
  RELEASE,
  {
    starts: /^Migrating: (.+)$/,
    ends: /^Migrated in /,
    text: { done: 'Migrated with', now: 'Migrating with', next: 'Migrate' },
    code: (line) => /^Migrating: (.+)$/.exec(line)?.[1],
    optional: true,
  },
  { ends: /^Started .+ on port /, text: { done: 'Started the new version', now: 'Starting the new version', next: 'Start the new version' } },
  {
    ends: /^Answers (\S+) with /,
    text: { done: 'Answers on', now: 'Waiting for it to answer', next: 'Check that it answers' },
    code: (line) => /^Answers (\S+) with /.exec(line)?.[1],
  },
]

/** What a deploy went through, read from its log: the server writes a line as each step ends. */
export function deploySteps(d: DeploymentDetail, now = Date.now()): DeployStep[] {
  const last: Shape = { ends: /^Ready$/, text: { done: 'Live', now: 'Switching over', next: 'Go live' } }
  const running = d.status === 'pending' || d.status === 'deploying'
  const at = (re: RegExp) => d.events.findIndex((e) => re.test(e.message))
  const shapes = [...(d.kind === 'site' ? SITE : APP), last].filter((s) => !s.optional || at(s.ends) >= 0 || (s.starts && at(s.starts) >= 0))

  let from = Date.parse(d.created_at)
  let open = true
  return shapes.map((s) => {
    const end = at(s.ends)
    const begin = s.starts ? at(s.starts) : -1
    const line = d.events[begin >= 0 ? begin : end]?.message
    const code = line ? s.code?.(line) : undefined
    if (end >= 0) {
      const t = Date.parse(d.events[end].at)
      const secs = Math.max(0, (t - from) / 1000)
      from = t
      const where = s === last && d.url ? ` at ${hostOf(d.url)}` : ''
      return { text: s.text.done + where, code, state: 'done', secs }
    }
    if (open) {
      open = false
      if (running) return { text: s.text.now, code, state: 'now', secs: Math.max(0, (now - from) / 1000) }
      if (d.status === 'failed') return { text: s.text.next, code, state: 'failed', note: d.error ?? undefined }
    }
    return { text: s.text.next, code, state: 'next' }
  })
}
