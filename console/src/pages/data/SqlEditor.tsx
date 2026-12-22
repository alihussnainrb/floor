import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ClockIcon,
  DatabaseIcon,
  FileTextIcon,
  HistoryIcon,
  PlayIcon,
  PlusIcon,
  SaveIcon,
  ShieldCheckIcon,
  TableIcon,
  Trash2Icon,
  Undo2Icon,
  XIcon,
} from 'lucide-react'
import { type KeyboardEvent, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Link, useSearchParams } from 'react-router'

import { EmptyState } from '@/components/layout/EmptyState'
import { LoadError, LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type SavedQuery, type SqlResult, type SqlTable, api, errorMessage } from '@/lib/api'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useProjectData } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { MOD, cn, formatAgo } from '@/lib/utils'

// Data › SQL editor (Round 10, 10I-10K): one page, no side columns. Query tabs across the top,
// the editor, then what the statement gave back. Reads run read-only and roll back; a write
// stops before its commit and waits for you (60 s), showing what it changed.

interface Tab {
  id: string
  name: string
  sql: string
  /** The saved query it was opened from (or saved as). */
  saved?: string
}

interface Tabs {
  tabs: Tab[]
  active: string
}

const newId = () => Math.random().toString(36).slice(2, 10)

function blankTab(n = 1): Tab {
  return { id: newId(), name: n === 1 ? 'Untitled query' : `Untitled query ${n}`, sql: '' }
}

/** The open tabs, kept in this browser per project. */
function useTabs(slug: string): [Tabs, (fn: (t: Tabs) => Tabs) => void] {
  const key = `floor.sql.tabs.${slug}`
  const [tabs, setTabs] = useState<Tabs>(() => {
    try {
      const t = JSON.parse(localStorage.getItem(key) ?? '') as Tabs
      if (t.tabs.length && t.tabs.some((x) => x.id === t.active)) return t
    } catch {
      // nothing kept yet
    }
    const first = blankTab()
    return { tabs: [first], active: first.id }
  })
  const update = useCallback(
    (fn: (t: Tabs) => Tabs) =>
      setTabs((t) => {
        const next = fn(t)
        try {
          localStorage.setItem(key, JSON.stringify(next))
        } catch {
          // private window: for this visit only
        }
        return next
      }),
    [key],
  )
  return [tabs, update]
}

// ---------- Highlighting ----------

const KEYWORDS = new Set(
  `select from where and or not in is null as on join left right inner outer full cross group by order having limit offset
  insert into values update set delete returning create table view index drop alter add column primary key references
  unique default with distinct union all except intersect case when then else end exists between like ilike asc desc
  true false cast interval begin commit rollback explain analyze grant revoke if materialized using over partition
  window filter lateral natural do nothing conflict truncate sequence schema extension function returns language`
    .split(/\s+/)
    .filter(Boolean),
)

type Token = { t: 'kw' | 'str' | 'num' | 'com' | 'plain'; s: string }

function tokenize(sql: string): Token[] {
  const out: Token[] = []
  const re = /(--[^\n]*|\/\*[\s\S]*?(?:\*\/|$))|('(?:[^']|'')*'?)|("(?:[^"]|"")*"?)|(\b\d+(?:\.\d+)?\b)|([A-Za-z_][A-Za-z0-9_$]*)|([\s\S])/g
  for (const m of sql.matchAll(re)) {
    if (m[1]) out.push({ t: 'com', s: m[1] })
    else if (m[2]) out.push({ t: 'str', s: m[2] })
    else if (m[3]) out.push({ t: 'plain', s: m[3] })
    else if (m[4]) out.push({ t: 'num', s: m[4] })
    else if (m[5]) out.push({ t: KEYWORDS.has(m[5].toLowerCase()) ? 'kw' : 'plain', s: m[5] })
    else out.push({ t: 'plain', s: m[6] })
  }
  return out
}

const tokenClass: Record<Token['t'], string> = {
  kw: 'text-info',
  str: 'text-success',
  num: 'text-warning',
  com: 'text-faint italic',
  plain: '',
}

/** A textarea over its own highlighted copy, with line numbers. */
function CodeArea({
  value,
  onChange,
  onRun,
  onCursor,
  errorLine,
}: {
  value: string
  onChange: (v: string) => void
  onRun: () => void
  onCursor: (line: number, col: number) => void
  errorLine?: number | null
}) {
  const area = useRef<HTMLTextAreaElement>(null)
  const pre = useRef<HTMLPreElement>(null)
  const gutter = useRef<HTMLDivElement>(null)
  const lines = value.split('\n').length
  const tokens = useMemo(() => tokenize(value), [value])
  const cursor = () => {
    const el = area.current
    if (!el) return
    const before = el.value.slice(0, el.selectionStart)
    const line = before.split('\n').length
    onCursor(line, before.length - before.lastIndexOf('\n'))
  }
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
      e.preventDefault()
      onRun()
      return
    }
    if (e.key === 'Tab' && !e.shiftKey) {
      e.preventDefault()
      const el = e.currentTarget
      const { selectionStart: a, selectionEnd: b } = el
      onChange(`${value.slice(0, a)}  ${value.slice(b)}`)
      requestAnimationFrame(() => el.setSelectionRange(a + 2, a + 2))
    }
  }
  const sync = () => {
    if (!area.current) return
    if (pre.current) {
      pre.current.scrollTop = area.current.scrollTop
      pre.current.scrollLeft = area.current.scrollLeft
    }
    if (gutter.current) gutter.current.scrollTop = area.current.scrollTop
  }
  const text = 'font-mono text-[13px] leading-[22px] tracking-normal'
  return (
    <div className="relative flex min-h-[180px] flex-1 overflow-hidden">
      <div ref={gutter} aria-hidden="true" className={cn('w-12 shrink-0 overflow-hidden py-3 pr-3 text-right text-faint select-none', text)}>
        {Array.from({ length: lines }, (_, i) => (
          <div key={i} className={cn(errorLine === i + 1 && 'text-destructive')}>
            {i + 1}
          </div>
        ))}
      </div>
      <div className="relative min-w-0 flex-1">
        <pre ref={pre} aria-hidden="true" className={cn('pointer-events-none absolute inset-0 m-0 overflow-hidden py-3 pr-4 whitespace-pre text-heading', text)}>
          {tokens.map((tk, i) =>
            tk.t === 'plain' ? (
              tk.s
            ) : (
              <span key={i} className={tokenClass[tk.t]}>
                {tk.s}
              </span>
            ),
          )}
          {'\n'}
        </pre>
        <textarea
          ref={area}
          aria-label="SQL"
          spellCheck={false}
          autoCapitalize="off"
          autoComplete="off"
          value={value}
          placeholder="select * from …"
          onChange={(e) => {
            onChange(e.target.value)
            cursor()
          }}
          onKeyDown={onKey}
          onKeyUp={cursor}
          onClick={cursor}
          onScroll={sync}
          className={cn(
            'absolute inset-0 m-0 resize-none overflow-auto border-0 bg-transparent py-3 pr-4 whitespace-pre text-transparent caret-ink outline-none placeholder:text-faint',
            text,
          )}
        />
      </div>
    </div>
  )
}

// ---------- Results ----------

function ResultTable({ r }: { r: SqlResult }) {
  if (!r.columns.length) return null
  return (
    <div className="min-h-0 flex-1 overflow-auto">
      <table className="w-max min-w-full border-collapse text-[13px]">
        <thead className="sticky top-0 z-10 bg-card">
          <tr>
            <th className="w-12 border-b border-divider px-3 py-1.5 text-right font-normal text-faint">#</th>
            {r.columns.map((c, i) => (
              <th key={i} className="border-b border-divider px-3 py-1.5 text-left align-bottom font-medium text-heading">
                <div>{c.name}</div>
                <div className="font-mono text-[11px] font-normal text-faint">{c.type}</div>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {r.rows.map((row, i) => (
            <tr key={i} className="hover:bg-inner">
              <td className="border-b border-divider px-3 py-1.5 text-right text-faint tabular-nums">{i + 1}</td>
              {row.map((v, j) => (
                <td key={j} className="max-w-[420px] truncate border-b border-divider px-3 py-1.5 font-mono text-[12.5px]" title={v ?? 'NULL'}>
                  {v === null ? <span className="text-faint italic">NULL</span> : v}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

function Countdown({ until }: { until: string }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  return <>{Math.max(0, Math.round((Date.parse(until) - now) / 1000))} s</>
}

/** A write that stopped before its commit: what it changed, and the two ways out. */
function Review({ slug, r, onDone }: { slug: string; r: SqlResult; onDone: (committed: boolean | null) => void }) {
  const qc = useQueryClient()
  const finish = useMutation({
    mutationFn: (commit: boolean) => api.sqlFinish(slug, r.pending!.id, commit),
    onSuccess: (done, commit) => {
      void qc.invalidateQueries({ queryKey: ['sql', slug] })
      toast.success(commit ? `Committed${done.rows_affected ? ` ${done.rows_affected} ${done.rows_affected === 1 ? 'row' : 'rows'}` : ''}` : 'Rolled back: nothing changed')
      onDone(commit)
    },
  })
  const n = r.rows_affected
  const expired = Date.parse(r.pending!.expires_at) < Date.now()
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <p className="m-0 px-4 py-3 text-[13.5px] text-subtle">
        <b className="font-medium text-heading">
          {n ? `${n} ${n === 1 ? 'row changes' : 'rows change'}.` : 'Nothing has been written yet.'}
        </b>{' '}
        Floor ran it inside a transaction and stopped before the commit, so nothing has changed yet.
        {r.columns.length ? '' : n ? ' Add RETURNING * to see the rows here.' : ''}
      </p>
      <ResultTable r={r} />
      <div className="flex flex-wrap items-center gap-3 border-t border-divider px-4 py-2.5">
        <span className="flex min-w-0 flex-1 items-center gap-2 text-[13px] text-muted-foreground">
          <HistoryIcon className="size-4 shrink-0" aria-hidden="true" />
          The SQL and who ran it go to the audit log.{' '}
          {expired ? 'It rolled back by itself.' : (
            <span>
              Rolls back by itself in <Countdown until={r.pending!.expires_at} />.
            </span>
          )}
        </span>
        {finish.error ? <span role="alert" className="text-[13px] text-destructive">{errorMessage(finish.error)}</span> : null}
        <Button variant="secondary" size="sm" disabled={finish.isPending} onClick={() => finish.mutate(false)}>
          <Undo2Icon />
          Roll back
        </Button>
        <Button size="sm" disabled={finish.isPending || expired} data-agent-confirm="Commits the change to the project's database" onClick={() => finish.mutate(true)}>
          Commit{n ? ` ${n} ${n === 1 ? 'row' : 'rows'}` : ''}
        </Button>
      </div>
    </div>
  )
}

function ErrorView({ e }: { e: NonNullable<SqlResult['error']> }) {
  return (
    <div className="flex items-start gap-3 px-4 py-4">
      <span aria-hidden="true" className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-destructive-bg text-destructive">
        <XIcon className="size-4" />
      </span>
      <div className="flex min-w-0 flex-col gap-0.5">
        <span className="text-heading">{e.message}</span>
        <span className="text-[12.5px] text-muted-foreground">
          {[e.line ? `Line ${e.line}${e.column ? `, column ${e.column}` : ''}` : null, e.code ? `SQLSTATE ${e.code}` : null, 'Nothing changed'].filter(Boolean).join(' · ')}
        </span>
      </div>
    </div>
  )
}

function History({ slug, onOpen }: { slug: string; onOpen: (sql: string) => void }) {
  const runs = useQuery({ queryKey: ['sql', slug, 'history'], queryFn: () => api.sqlHistory(slug) })
  if (runs.isLoadingError) return <LoadError error={runs.error} what="the history" />
  if (!runs.data?.length) return <p className="m-0 px-4 py-4 text-subtle">Nothing run yet. Each run shows here for 30 days.</p>
  const tone = { ok: 'neutral', error: 'danger', pending: 'info', committed: 'success', rolled_back: 'neutral', expired: 'warning' } as const
  const label = { ok: 'Read', error: 'Error', pending: 'Waiting', committed: 'Committed', rolled_back: 'Rolled back', expired: 'Rolled back by itself' }
  return (
    <ul className="m-0 min-h-0 flex-1 list-none overflow-auto p-0">
      {runs.data.map((r) => (
        <li key={r.id}>
          <button
            type="button"
            onClick={() => onOpen(r.sql)}
            className="flex w-full cursor-pointer items-center gap-3 border-0 border-b border-divider bg-transparent px-4 py-2 text-left hover:bg-inner"
          >
            <Badge tone={tone[r.outcome]}>{r.mode === 'explain' ? 'Explain' : label[r.outcome]}</Badge>
            <span className="min-w-0 flex-1 truncate font-mono text-[12.5px] text-heading">{r.sql.replace(/\s+/g, ' ')}</span>
            <span className="hidden shrink-0 text-[12.5px] text-muted-foreground md:inline">{r.actor}</span>
            <span className="w-16 shrink-0 text-right text-[12.5px] text-faint tabular-nums">{formatAgo(r.at, true)}</span>
          </button>
        </li>
      ))}
    </ul>
  )
}

function SaveDialog({ open, onOpenChange, initial, onSave, pending, error }: { open: boolean; onOpenChange: (o: boolean) => void; initial: string; onSave: (name: string) => void; pending: boolean; error: unknown }) {
  const [name, setName] = useState(initial)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Save query</DialogTitle>
          <DialogDescription>Everyone on this project can open it from Queries.</DialogDescription>
        </DialogHeader>
        <form
          id="sql-save"
          onSubmit={(e) => {
            e.preventDefault()
            if (name.trim()) onSave(name.trim())
          }}
        >
          <Field label="Name" htmlFor="sql-save-name">
            <Input id="sql-save-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Lights that went quiet" autoComplete="off" required />
          </Field>
          {error ? <p role="alert" className="m-0 mt-2 text-destructive">{errorMessage(error)}</p> : null}
        </form>
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button type="submit" form="sql-save" disabled={pending || !name.trim()}>
            Save
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

type Pane = 'results' | 'explain' | 'history'

const tableName = (t: SqlTable) => (t.schema === 'public' ? t.name : `${t.schema}.${t.name}`)

/** As written in SQL: a name that isn't plain lower case needs quotes. */
const tableSql = (name: string) =>
  `select *\nfrom ${name
    .split('.')
    .map((x) => (/^[a-z_][a-z0-9_]*$/.test(x) ? x : `"${x.replaceAll('"', '""')}"`))
    .join('.')}\nlimit 100;`

function tableNote(t: SqlTable) {
  if (t.kind !== 'table') return t.kind
  return t.rows_estimate != null ? `${t.rows_estimate.toLocaleString('en-GB')} rows` : `${t.columns.length} columns`
}

/** Before anything ran: an empty tab offers the project's tables and saved queries to start from. */
function Start({
  tables,
  saved,
  running,
  onTable,
  onSaved,
}: {
  tables: SqlTable[]
  saved: SavedQuery[]
  running: boolean
  onTable: (name: string) => void
  onSaved: (q: SavedQuery) => void
}) {
  if (running) return <p className="m-0 px-4 py-4 text-subtle">Running…</p>
  const row = 'flex w-full cursor-pointer items-center gap-2.5 rounded-lg border-0 bg-transparent px-2.5 py-1.5 text-left hover:bg-muted'
  return (
    <div className="@container flex min-h-0 flex-1 flex-col gap-6 overflow-auto px-4 py-4">
      <p className="m-0 max-w-[640px] text-subtle">
        Run a statement to see what it gives back. Reads never change anything; turn Read only off to write, and you&apos;ll see the change before it commits.
      </p>
      {tables.length || saved.length ? (
        <div className="grid max-w-[860px] gap-x-10 gap-y-6 @min-[640px]:grid-cols-2">
          {tables.length ? (
            <section aria-labelledby="sql-start-tables">
              <h2 id="sql-start-tables" className="m-0 mb-1.5 px-2.5 text-[12.5px] font-normal text-muted-foreground">
                Look at a table
              </h2>
              {tables.slice(0, 6).map((t) => (
                <button key={tableName(t)} type="button" className={row} onClick={() => onTable(tableName(t))}>
                  <TableIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate font-mono text-[13px] text-heading">{tableName(t)}</span>
                  <span className="text-[12.5px] text-faint tabular-nums">{tableNote(t)}</span>
                </button>
              ))}
            </section>
          ) : null}
          {saved.length ? (
            <section aria-labelledby="sql-start-saved">
              <h2 id="sql-start-saved" className="m-0 mb-1.5 px-2.5 text-[12.5px] font-normal text-muted-foreground">
                Open a saved query
              </h2>
              {saved.slice(0, 6).map((q) => (
                <button key={q.id} type="button" className={row} onClick={() => onSaved(q)}>
                  <FileTextIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
                  <span className="min-w-0 flex-1 truncate text-heading">{q.name}</span>
                  <span className="text-[12.5px] text-faint">{formatAgo(q.updated_at)}</span>
                </button>
              ))}
            </section>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}

export function SqlEditor() {
  useDocumentTitle('SQL editor')
  const { project, slug = '' } = useScopedProject()
  const qc = useQueryClient()
  const { db } = useProjectData(slug)
  const [state, setState] = useTabs(slug)
  const tab = state.tabs.find((t) => t.id === state.active) ?? state.tabs[0]
  const [readOnly, setReadOnly] = useState(true)
  const [pane, setPane] = useState<Pane>('results')
  // What each tab gave back, so switching tabs switches the answer with it.
  const [results, setResults] = useState<Record<string, SqlResult | null>>({})
  const [plans, setPlans] = useState<Record<string, SqlResult>>({})
  const result = results[tab.id] ?? null
  const plan = plans[tab.id] ?? null
  const [pos, setPos] = useState<[number, number]>([1, 1])
  const [saving, setSaving] = useState(false)

  const schema = useQuery({ queryKey: ['sql', slug, 'schema'], queryFn: () => api.sqlSchema(slug), enabled: !!db.data, staleTime: 60_000 })
  const saved = useQuery({ queryKey: ['sql', slug, 'saved'], queryFn: () => api.savedQueries(slug), enabled: !!slug })

  const setSql = (sql: string) => setState((s) => ({ ...s, tabs: s.tabs.map((t) => (t.id === tab.id ? { ...t, sql } : t)) }))
  /** Opens a tab (over an empty untitled one, rather than pile up blanks); its id. */
  const openTab = (t: Partial<Tab>) => {
    const blank = tab.sql.trim() || tab.saved ? null : tab
    const next = { ...blankTab(state.tabs.length + 1), ...t, ...(blank ? { id: blank.id } : null) }
    setState((s) => ({
      tabs: blank ? s.tabs.map((x) => (x.id === blank.id ? next : x)) : [...s.tabs, next],
      active: next.id,
    }))
    return next
  }
  const closeTab = (id: string) =>
    setState((s) => {
      const tabs = s.tabs.filter((t) => t.id !== id)
      if (!tabs.length) {
        const b = blankTab()
        return { tabs: [b], active: b.id }
      }
      return { tabs, active: s.active === id ? tabs[Math.max(0, s.tabs.findIndex((t) => t.id === id) - 1)].id : s.active }
    })

  const run = useMutation({
    mutationFn: ({ sql, write }: { id: string; sql: string; write: boolean }) => api.sqlRun(slug, sql, write),
    onSuccess: (r, { id }) => {
      setResults((all) => ({ ...all, [id]: r }))
      setPane('results')
      void qc.invalidateQueries({ queryKey: ['sql', slug, 'history'] })
    },
  })
  const explain = useMutation({
    mutationFn: ({ sql }: { id: string; sql: string }) => api.sqlExplain(slug, sql),
    onSuccess: (r, { id }) => {
      setPlans((all) => ({ ...all, [id]: r }))
      setPane('explain')
      void qc.invalidateQueries({ queryKey: ['sql', slug, 'history'] })
    },
  })
  const save = useMutation({
    mutationFn: (name: string) => (tab.saved ? api.updateSavedQuery(slug, tab.saved, name, tab.sql) : api.createSavedQuery(slug, name, tab.sql)),
    onSuccess: (q: SavedQuery) => {
      setState((s) => ({ ...s, tabs: s.tabs.map((t) => (t.id === tab.id ? { ...t, name: q.name, saved: q.id } : t)) }))
      void qc.invalidateQueries({ queryKey: ['sql', slug, 'saved'] })
      setSaving(false)
      toast.success(`Saved “${q.name}”`)
    },
  })
  const remove = useMutation({
    mutationFn: (id: string) => api.deleteSavedQuery(slug, id),
    onSuccess: () => void qc.invalidateQueries({ queryKey: ['sql', slug, 'saved'] }),
  })
  const holding = !!result?.pending && Date.parse(result.pending.expires_at) > Date.now()
  const doRun = () => {
    if (!tab.sql.trim() || run.isPending || holding) return
    run.mutate({ id: tab.id, sql: tab.sql, write: !readOnly })
  }
  /** A table's rows, or a saved query, read at once: opening one is asking to see it. */
  const openAndRun = (t: Partial<Tab> & { sql: string }) => {
    const { id } = openTab(t)
    run.mutate({ id, sql: t.sql, write: false })
  }
  const openTable = (name: string) => {
    const open = state.tabs.find((t) => t.name === name && t.sql === tableSql(name))
    if (!open) return openAndRun({ name, sql: tableSql(name) })
    setState((s) => ({ ...s, active: open.id }))
    run.mutate({ id: open.id, sql: open.sql, write: false })
  }
  const openSaved = (q: SavedQuery) => {
    const open = state.tabs.find((t) => t.saved === q.id)
    if (open) setState((s) => ({ ...s, active: open.id }))
    else openTab({ name: q.name, sql: q.sql, saved: q.id })
  }

  // `?table=lights`, from the database page: open it once, and leave the address clean.
  const [params, setParams] = useSearchParams()
  const asked = params.get('table')
  const tables = schema.data ?? []
  const known = !!asked && tables.some((t) => tableName(t) === asked)
  const opened = useRef<string | null>(null)
  useEffect(() => {
    if (!asked || !schema.data || opened.current === asked) return
    opened.current = asked
    setParams({}, { replace: true })
    if (known) openTable(asked)
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per address
  }, [asked, known, schema.data])
  const savedNow = saved.data?.find((q) => q.id === tab.saved)
  const dirty = tab.saved ? savedNow?.sql !== tab.sql : !!tab.sql.trim()

  if (db.isPending)
    return (
      <div className="px-4 pt-5 pb-12 sm:px-8 sm:pt-7">
        <PageSkeleton />
      </div>
    )
  if (db.isLoadingError)
    return (
      <div className="px-4 pt-5 pb-12 sm:px-8 sm:pt-7">
        <LoadErrorPage title="SQL editor" error={db.error} what="the database" />
      </div>
    )
  if (!db.data) {
    return (
      <div className="flex flex-col gap-6 px-4 pt-5 pb-12 sm:px-8 sm:pt-7">
        <PageHeader title="SQL editor" description="Look at the data, or change it in a transaction you can roll back." />
        <EmptyState
          icon={DatabaseIcon}
          title="No database yet"
          action={
            <Button asChild>
              <Link to={paths.database(slug)} className="no-underline">
                Set up the database
              </Link>
            </Button>
          }
        >
          {project?.name ?? 'This project'} has no Postgres database to query. Make one, then come back to run SQL against it.
        </EmptyState>
      </div>
    )
  }

  const errLine = pane === 'results' ? result?.error?.line : pane === 'explain' ? plan?.error?.line : null

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {/* Tabs and actions */}
      <div className="flex flex-wrap items-center gap-2 border-b border-divider px-4 py-2">
        <div role="tablist" aria-label="Queries" className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto max-md:basis-full">
          {state.tabs.map((t) => {
            const on = t.id === tab.id
            const changed = t.saved ? saved.data?.find((q) => q.id === t.saved)?.sql !== t.sql : !!t.sql.trim()
            return (
              <span key={t.id} className={cn('group flex h-8 shrink-0 items-center rounded-lg', on ? 'bg-active' : 'hover:bg-muted')}>
                <button
                  type="button"
                  role="tab"
                  aria-selected={on}
                  onClick={() => setState((s) => ({ ...s, active: t.id }))}
                  className={cn('flex cursor-pointer items-center gap-2 border-0 bg-transparent py-0 pr-1 pl-3 text-[13px]', on ? 'font-medium text-ink' : 'text-muted-foreground')}
                >
                  {changed && on ? <span aria-hidden="true" className="size-1.5 rounded-full bg-warning" /> : null}
                  {t.name}
                </button>
                <button
                  type="button"
                  aria-label={`Close ${t.name}`}
                  onClick={() => closeTab(t.id)}
                  className="mr-1 flex size-5 cursor-pointer items-center justify-center rounded border-0 bg-transparent text-faint opacity-0 group-hover:opacity-100 hover:text-ink focus-visible:opacity-100 aria-[current]:opacity-100"
                  aria-current={on || undefined}
                >
                  <XIcon className="size-3.5" />
                </button>
              </span>
            )
          })}
          <Button variant="ghost" size="icon" aria-label="New query" className="size-8" onClick={() => setState((s) => {
            const b = blankTab(s.tabs.length + 1)
            return { tabs: [...s.tabs, b], active: b.id }
          })}>
            <PlusIcon />
          </Button>
        </div>

        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="sm">
              <TableIcon />
              Tables
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent className="max-h-[420px] w-72">
            {schema.isPending ? <p className="m-0 px-2.5 py-1.5 text-muted-foreground">Loading…</p> : null}
            {schema.error ? <p className="m-0 px-2.5 py-1.5 text-destructive">{errorMessage(schema.error)}</p> : null}
            {schema.data && !tables.length ? <p className="m-0 px-2.5 py-1.5 text-muted-foreground">No tables yet</p> : null}
            {tables.map((t: SqlTable) => {
              const name = tableName(t)
              return (
                <DropdownMenuItem key={name} onSelect={() => openTable(name)}>
                  <TableIcon />
                  <span className="min-w-0 flex-1 truncate font-mono text-[12.5px]">{name}</span>
                  <span className="text-[12px] text-faint tabular-nums">{tableNote(t)}</span>
                </DropdownMenuItem>
              )
            })}
          </DropdownMenuContent>
        </DropdownMenu>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="sm">
              <FileTextIcon />
              Queries
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent className="max-h-[420px] w-72">
            {!saved.data?.length ? <p className="m-0 px-2.5 py-1.5 text-muted-foreground">No saved queries yet. Save one to share it with the project.</p> : null}
            {saved.data?.map((q) => (
              <DropdownMenuItem
                key={q.id}
                onSelect={() => openSaved(q)}
              >
                <FileTextIcon />
                <span className="min-w-0 flex-1 truncate">{q.name}</span>
                <span className="text-[12px] text-faint">{formatAgo(q.updated_at, true)}</span>
              </DropdownMenuItem>
            ))}
            {tab.saved ? (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem tone="danger" onSelect={() => remove.mutate(tab.saved!)}>
                  <Trash2Icon />
                  Delete “{tab.name}”
                </DropdownMenuItem>
              </>
            ) : null}
          </DropdownMenuContent>
        </DropdownMenu>

        <span aria-hidden="true" className="mx-1 h-5 w-px bg-divider" />
        <label className="flex cursor-pointer items-center gap-2 text-[13px] text-heading">
          <Switch checked={readOnly} onCheckedChange={setReadOnly} aria-label="Read only" />
          Read only
        </label>
        <Button variant="ghost" size="sm" disabled={!tab.sql.trim() || explain.isPending} onClick={() => explain.mutate({ id: tab.id, sql: tab.sql })}>
          Explain
        </Button>
        <Button variant="secondary" size="sm" disabled={!tab.sql.trim() || (!!tab.saved && !dirty)} onClick={() => (tab.saved ? save.mutate(tab.name) : setSaving(true))}>
          <SaveIcon />
          Save
        </Button>
        <Button size="sm" disabled={!tab.sql.trim() || run.isPending || holding} onClick={doRun} aria-keyshortcuts="Control+Enter Meta+Enter">
          <PlayIcon />
          {run.isPending ? 'Running…' : readOnly ? 'Run' : 'Run write'}
          <kbd className="ml-1 rounded max-md:hidden bg-[color-mix(in_oklab,white_16%,transparent)] px-1 font-sans text-[11px]">{MOD === '⌘' ? '⌘↵' : 'Ctrl ↵'}</kbd>
        </Button>
      </div>

      {/* Editor */}
      <div className="flex max-h-[45%] min-h-[180px] flex-col border-b border-divider">
        <CodeArea value={tab.sql} onChange={setSql} onRun={doRun} onCursor={(l, c) => setPos([l, c])} errorLine={errLine} />
      </div>

      {/* Results */}
      <div className="flex min-h-0 flex-1 flex-col">
        <div className="flex items-center gap-5 border-b border-divider px-4">
          {(
            [
              ['results', holding ? 'Review' : 'Results', result && !result.error ? (holding ? result.rows_affected : result.row_count) : null],
              ['explain', 'Explain', null],
              ['history', 'History', null],
            ] as const
          ).map(([id, label, n]) => (
            <button
              key={id}
              type="button"
              onClick={() => setPane(id)}
              className={cn(
                '-mb-px flex h-10 cursor-pointer items-center gap-1.5 border-0 border-b-2 bg-transparent px-0 text-[13px]',
                pane === id ? 'border-ink font-medium text-ink' : 'border-transparent text-muted-foreground hover:text-ink',
              )}
            >
              {label}
              {n !== null ? <span className="text-faint tabular-nums">{n.toLocaleString('en-GB')}</span> : null}
            </button>
          ))}
          <span className="flex-1" />
          {holding ? <Badge tone="info">Waiting for you</Badge> : result && !result.error && pane === 'results' ? <span className="text-[12.5px] text-faint tabular-nums">{result.ms} ms</span> : null}
        </div>
        {pane === 'results' ? (
          run.error ? (
            <p role="alert" className="m-0 px-4 py-4 text-destructive">{errorMessage(run.error)}</p>
          ) : !result ? (
            <Start
              tables={tab.sql.trim() ? [] : tables}
              saved={tab.sql.trim() ? [] : (saved.data ?? [])}
              running={run.isPending}
              onTable={openTable}
              onSaved={openSaved}
            />
          ) : result.error ? (
            <ErrorView e={result.error} />
          ) : result.pending ? (
            <Review slug={slug} r={result} onDone={() => setResults((all) => ({ ...all, [tab.id]: null }))} />
          ) : (
            <div className="flex min-h-0 flex-1 flex-col">
              {result.columns.length ? (
                <ResultTable r={result} />
              ) : (
                <p className="m-0 px-4 py-4 text-subtle">{result.rows_affected ? `${result.rows_affected} rows.` : 'Done. It returned no rows.'}</p>
              )}
              {result.truncated ? (
                <p className="m-0 border-t border-divider px-4 py-2 text-[12.5px] text-muted-foreground">
                  Showing the first {result.rows.length.toLocaleString('en-GB')} of {result.more ? 'more than ' : ''}
                  {result.row_count.toLocaleString('en-GB')} rows. Add a LIMIT or a WHERE to see others.
                </p>
              ) : null}
            </div>
          )
        ) : pane === 'explain' ? (
          explain.error ? (
            <p role="alert" className="m-0 px-4 py-4 text-destructive">{errorMessage(explain.error)}</p>
          ) : !plan ? (
            <p className="m-0 px-4 py-4 text-subtle">Explain shows the plan Postgres would use, without running the statement.</p>
          ) : plan.error ? (
            <ErrorView e={plan.error} />
          ) : (
            <pre className="m-0 min-h-0 flex-1 overflow-auto px-4 py-3 font-mono text-[12.5px] leading-[20px] text-heading">{plan.rows.map((r) => r[0]).join('\n')}</pre>
          )
        ) : (
          <History slug={slug} onOpen={(sql) => openTab({ sql })} />
        )}
      </div>

      {/* Status bar */}
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1 border-t border-divider px-4 py-2 text-[12.5px] text-muted-foreground">
        <span className="flex items-center gap-1.5">
          <DatabaseIcon className="size-3.5" aria-hidden="true" />
          <span className="font-mono">
            {db.data.name} as {db.data.role}
          </span>
        </span>
        <span className="flex items-center gap-1.5">
          <ClockIcon className="size-3.5" aria-hidden="true" />
          Stops after 30 s · first 1,000 rows
        </span>
        <span className="flex items-center gap-1.5">
          <ShieldCheckIcon className="size-3.5" aria-hidden="true" />
          {readOnly ? 'Read only: nothing changes' : 'Writes ask before they commit'}
        </span>
        <span className="ml-auto tabular-nums">
          Ln {pos[0]}, Col {pos[1]}
        </span>
      </div>

      {saving ? <SaveDialog open onOpenChange={setSaving} initial={tab.name.startsWith('Untitled') ? '' : tab.name} onSave={(n) => save.mutate(n)} pending={save.isPending} error={save.error} /> : null}
    </div>
  )
}
