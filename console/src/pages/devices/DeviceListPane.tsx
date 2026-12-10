import { ChevronDownIcon, PlusIcon, SearchIcon, XIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useLocation } from 'react-router'

import { ClaimCodesDialog } from '@/components/devices/ClaimCodesDialog'
import { ProjectPill } from '@/components/layout/Sidebar'
import { shortFingerprint, site } from '@/components/devices/shared'
import { ScrollArea } from '@/components/ui/scroll-area'
import type { Device, Project } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDevices } from '@/lib/queries'
import { cn, secondsSince } from '@/lib/utils'

type Filter = 'all' | 'online' | 'waiting' | 'offline'

/** How long ago, as short as a list wants it: 4s, 6m, 3h, 2d. */
function short(iso: string | null) {
  if (!iso) return '—'
  const s = Math.max(0, secondsSince(iso))
  if (s < 60) return `${Math.round(s)}s`
  if (s < 3600) return `${Math.round(s / 60)}m`
  if (s < 86400) return `${Math.round(s / 3600)}h`
  return `${Math.round(s / 86400)}d`
}

function StateIcon({ state }: { state: 'waiting' | 'online' | 'offline' }) {
  if (state === 'waiting') return <span aria-hidden="true" className="size-3 shrink-0 rounded-full border-[1.5px] border-warning" />
  return (
    <span aria-hidden="true" className="flex size-3 shrink-0 items-center justify-center">
      <span className={cn('size-2 rounded-full', state === 'online' ? 'bg-success' : 'border-[1.5px] border-faint')} />
    </span>
  )
}

function Row({ d, state, selected }: { d: Device; state: 'waiting' | 'online' | 'offline'; selected: boolean }) {
  return (
    <Link
      to={paths.device(d.project, d.id)}
      aria-current={selected ? 'page' : undefined}
      className={cn(
        'flex h-[42px] items-center gap-2.5 border-b border-divider px-4 text-[13px] no-underline transition-colors hover:bg-muted',
        selected && 'bg-active shadow-[inset_2px_0_0_var(--brand)] hover:bg-active',
      )}
    >
      <StateIcon state={state} />
      <span className="w-[96px] shrink-0 truncate font-medium text-ink">{d.hardware_id}</span>
      {state === 'waiting' ? (
        <span className="min-w-0 flex-1 truncate text-faint">
          Fingerprint <span className="font-mono text-[11.5px] text-muted-foreground">{shortFingerprint(d.key_fingerprint)}</span>
        </span>
      ) : (
        <span className="min-w-0 flex-1 truncate text-muted-foreground">{site(d) ?? d.kind ?? ''}</span>
      )}
      {d.firmware_version && state !== 'waiting' ? (
        <span className="flex h-5 shrink-0 items-center rounded-full border border-border px-[7px] font-mono text-[11px] text-subtle">
          {d.firmware_version}
        </span>
      ) : null}
      <span className="w-8 shrink-0 text-right text-[12px] text-faint tabular-nums">
        {short(state === 'waiting' ? d.claimed_at : d.last_seen_at)}
      </span>
    </Link>
  )
}

/**
 * The fleet as a list pane beside a device (round 4): grouped by state, filters as pills, the
 * open device marked. Shown on wide screens next to a device's page.
 */
export function DeviceListPane({ slug, project }: { slug: string; project?: Project }) {
  const devices = useDevices(true, slug)
  const { pathname } = useLocation()
  const [filter, setFilter] = useState<Filter>('all')
  const [q, setQ] = useState('')
  const [searching, setSearching] = useState(false)
  const [codes, setCodes] = useState(false)
  const [closed, setClosed] = useState<Record<string, boolean>>({})
  const openId = decodeURIComponent(pathname.split('/').filter(Boolean).pop() ?? '')

  const query = q.trim().toLowerCase()
  const all = (devices.data ?? []).filter((d) => d.project === slug && d.status !== 'revoked')
  const match = (d: Device) =>
    !query || d.hardware_id.toLowerCase().includes(query) || (site(d) ?? '').toLowerCase().includes(query)
  const waiting = all.filter((d) => d.status === 'pending')
  const online = all.filter((d) => d.status === 'active' && d.online)
  const offline = all.filter((d) => d.status === 'active' && !d.online)
  const groups = [
    { key: 'waiting' as const, label: 'Waiting to join', items: waiting },
    { key: 'offline' as const, label: 'Offline', items: offline },
    { key: 'online' as const, label: 'Online', items: online },
  ].filter((g) => (filter === 'all' || filter === g.key) && g.items.some(match))
  const pills: { key: Filter; label: string; n: number }[] = [
    { key: 'all', label: 'All', n: all.length },
    { key: 'online', label: 'Online', n: online.length },
    { key: 'waiting', label: 'Waiting', n: waiting.length },
    { key: 'offline', label: 'Offline', n: offline.length },
  ]

  return (
    <section aria-label="Devices" className="flex w-[380px] shrink-0 flex-col overflow-hidden rounded-xl border border-border bg-card">
      <div className="flex h-12 shrink-0 items-center gap-2 border-b border-divider pr-2.5 pl-3">
        {project ? (
          <>
            <ProjectPill project={project} />
            <span aria-hidden="true" className="text-[16px] font-light text-[color-mix(in_oklab,var(--faint)_60%,transparent)]">
              /
            </span>
          </>
        ) : null}
        <Link to={paths.devices(slug)} className="text-[14px] font-medium text-ink no-underline">
          Devices
        </Link>
        <span className="text-faint tabular-nums">{all.length}</span>
        <span className="flex-1" />
        <button
          type="button"
          aria-pressed={searching}
          onClick={() => {
            setSearching((o) => !o)
            setQ('')
          }}
          className="flex size-7 cursor-pointer items-center justify-center rounded-[7px] border-0 bg-transparent text-muted-foreground hover:bg-active hover:text-ink"
        >
          {searching ? <XIcon className="size-3.5" aria-hidden="true" /> : <SearchIcon className="size-3.5" aria-hidden="true" />}
          <span className="sr-only">{searching ? 'Close search' : 'Search devices'}</span>
        </button>
        <button
          type="button"
          onClick={() => setCodes(true)}
          className="flex h-7 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-[color-mix(in_oklab,var(--ink)_4%,transparent)] pr-2.5 pl-2 text-[12.5px] text-foreground hover:bg-active"
        >
          <PlusIcon className="size-3.5" aria-hidden="true" />
          Add
          <span className="sr-only"> devices with claim codes</span>
        </button>
      </div>
      {searching ? (
        <label className="flex h-10 shrink-0 items-center gap-2 border-b border-divider px-4 text-faint">
          <span className="sr-only">Search devices</span>
          <input
            type="search"
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="ID or site…"
            className="min-w-0 flex-1 border-0 bg-transparent text-[13px] text-ink outline-none placeholder:text-faint"
          />
        </label>
      ) : null}
      <div role="radiogroup" aria-label="Show" className="flex h-[46px] shrink-0 items-center gap-1.5 border-b border-divider px-4">
        {pills.map((p) => (
          <button
            key={p.key}
            type="button"
            role="radio"
            aria-checked={filter === p.key}
            onClick={() => setFilter(p.key)}
            className={cn(
              'flex h-7 cursor-pointer items-center gap-1.5 rounded-full border px-[11px] text-[12.5px] whitespace-nowrap transition-colors',
              filter === p.key
                ? 'border-[color-mix(in_oklab,var(--ink)_12%,transparent)] bg-active font-medium text-ink'
                : 'border-border bg-transparent text-subtle hover:text-ink',
            )}
          >
            {p.label} <span className="font-normal text-faint tabular-nums">{p.n}</span>
          </button>
        ))}
      </div>
      <ScrollArea className="min-h-0 flex-1">
        {devices.isPending ? <p className="m-0 p-4 text-[13px] text-muted-foreground">Loading devices…</p> : null}
        {devices.isSuccess && groups.length === 0 ? (
          <p className="m-0 p-4 text-[13px] text-subtle">{all.length ? 'No device matches.' : 'No devices yet.'}</p>
        ) : null}
        {groups.map((g) => {
          const open = !closed[g.key]
          const items = g.items.filter(match)
          return (
            <div key={g.key} role="group" aria-label={g.label}>
              <div className="flex h-[34px] items-center gap-2 border-b border-divider bg-[color-mix(in_oklab,var(--ink)_2%,transparent)] pr-3 pl-4">
                <button
                  type="button"
                  aria-expanded={open}
                  onClick={() => setClosed((c) => ({ ...c, [g.key]: open }))}
                  className="flex cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-[13px] font-medium text-foreground"
                >
                  <ChevronDownIcon className={cn('size-3 text-faint transition-transform', !open && '-rotate-90')} aria-hidden="true" />
                  <StateIcon state={g.key} />
                  {g.label}
                  <span className="font-normal text-faint tabular-nums">{items.length}</span>
                </button>
                {g.key === 'waiting' ? (
                  <Link
                    to={`${paths.devices(slug)}?status=pending`}
                    className="ml-auto flex h-6 items-center rounded-full border border-warning-border bg-warning-bg px-2.5 text-[12px] font-medium text-warning-ink no-underline"
                  >
                    Review {items.length}
                  </Link>
                ) : null}
              </div>
              {open ? items.map((d) => <Row key={d.id} d={d} state={g.key} selected={d.id === openId} />) : null}
            </div>
          )
        })}
      </ScrollArea>
      <div className="flex shrink-0 items-center gap-2 border-t border-divider px-4 py-3 text-[12px] text-faint">
        <span aria-hidden="true" className="size-1.5 rounded-full bg-success" />
        Live, refreshed every 10 s
      </div>
      <ClaimCodesDialog open={codes} onOpenChange={setCodes} />
    </section>
  )
}
