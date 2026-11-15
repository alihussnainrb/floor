import { TriangleAlertIcon } from 'lucide-react'
import { useMemo, useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { projectOwners } from '@/components/maps/scope'
import { kindLabel, kindTone } from '@/components/maps/shared'
import { SecretOnce } from '@/components/SecretOnce'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  errorMessage,
  type MapKey,
  type MapKeyKind,
  type MapKeySecret,
  type MapOwner,
  type MapUsageRow,
} from '@/lib/api'
import {
  useCreateMapKey,
  useLinkMapOwner,
  useMapKeys,
  useMapOwners,
  useMapUsage,
  useProjects,
  useRevokeMapKey,
  useRotateMapKey,
} from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { formatWhen } from '@/lib/utils'

const DEFAULT_RPM: Record<MapKeyKind, number> = { server: 6000, browser: 3000, public: 1200 }

/** Usage classes in three groups, as the chart shows them. */
const GROUPS = [
  { name: 'Basemap, style, fonts', colour: '#0E92AE', classes: ['tiles', 'style', 'fonts', 'data'] },
  { name: 'Things and live', colour: '#7CC7D8', classes: ['things', 'features', 'live'] },
  { name: 'Search, routes, writes', colour: '#F2A100', classes: ['search', 'route', 'write'] },
]

function short(n: number) {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 2)} M`
  if (n >= 1000) return `${Math.round(n / 1000)} k`
  return String(n)
}

function sites(k: MapKey) {
  if (k.kind === 'server') return 'Servers only'
  const list = k.origins.includes('*') ? 'Any site' : k.origins.join(', ') || 'No sites yet'
  return k.allow_no_origin ? `${list}, and apps` : list
}

function hoursUntil(iso: string) {
  return Math.max(0, Math.round((new Date(iso).getTime() - Date.now()) / 3_600_000))
}

function Shown({ result, onClose }: { result: MapKeySecret | null; onClose: () => void }) {
  return (
    <Dialog open={!!result} onOpenChange={(o) => !o && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            The {result?.key.name} key for {result?.key.owner_name}
          </DialogTitle>
          <DialogDescription>
            {result?.old_stops_at
              ? `A new secret. The old one works until ${new Date(result.old_stops_at).toLocaleString()}, so the product can be updated without a gap.`
              : 'Put it in the product’s map settings.'}
          </DialogDescription>
        </DialogHeader>
        {result ? <SecretOnce secret={result.secret} note="This is the only time it is shown: Floor keeps only its hash." /> : null}
        <DialogFooter>
          <Button onClick={onClose}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function NewKeyDialog({
  open,
  owners,
  onOpenChange,
  onCreated,
}: {
  open: boolean
  /** Who the key can be for: on a project's page, the owners linked to it. */
  owners: MapOwner[]
  onOpenChange: (o: boolean) => void
  onCreated: (r: MapKeySecret) => void
}) {
  const create = useCreateMapKey()
  const [picked, setPicked] = useState('')
  const owner = owners.some((o) => o.id === picked) ? picked : owners.length === 1 ? owners[0]!.id : ''
  const [name, setName] = useState('')
  const [kind, setKind] = useState<MapKeyKind>('browser')
  const [origins, setOrigins] = useState('')
  const [noOrigin, setNoOrigin] = useState(false)
  const [rpm, setRpm] = useState('')
  const rate = rpm.trim() ? Number(rpm) : DEFAULT_RPM[kind]
  const valid = owner && name.trim() && Number.isInteger(rate) && rate >= 1 && rate <= 1_000_000

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    try {
      const r = await create.mutateAsync({
        owner,
        name: name.trim(),
        kind,
        origins:
          kind === 'server'
            ? []
            : origins
                .split(/[\n,]/)
                .map((o) => o.trim())
                .filter(Boolean),
        allow_no_origin: kind !== 'server' && noOrigin,
        rpm: rate,
      })
      setName('')
      setOrigins('')
      setRpm('')
      onOpenChange(false)
      onCreated(r)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New map key</DialogTitle>
          <DialogDescription>
            A server key is for the product's backend; a browser key works only from the sites it names; a public key
            sees only public layers.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4">
          <div className="flex flex-wrap gap-3">
            <div className="flex-[1_1_180px]">
              <Field label="Owner" htmlFor="mk-owner">
                <Select
                  id="mk-owner"
                  value={owner}
                  onValueChange={setPicked}
                  placeholder={owners.length ? 'Choose' : 'None linked'}
                  disabled={owners.length === 0}
                  options={owners.map((o) => ({ value: o.id, label: o.name }))}
                />
              </Field>
            </div>
            <div className="flex-[1_1_140px]">
              <Field label="Kind" htmlFor="mk-kind">
                <Select
                  id="mk-kind"
                  value={kind}
                  onValueChange={(v) => setKind(v as MapKeyKind)}
                  options={(['server', 'browser', 'public'] as const).map((k) => ({ value: k, label: kindLabel[k] }))}
                />
              </Field>
            </div>
          </div>
          {owners.length === 0 ? (
            <p className="m-0 text-[13px] text-subtle">
              No map owner is linked to this project yet. Link one under Owners first.
            </p>
          ) : null}
          <Field label="Name" htmlFor="mk-name" hint="What it is for, e.g. portal or backend">
            <Input id="mk-name" value={name} onChange={(e) => setName(e.target.value)} maxLength={80} />
          </Field>
          {kind !== 'server' ? (
            <>
              <Field
                label="Sites"
                htmlFor="mk-origins"
                hint="One a line: https://app.example.com, https://*.example.com, or * for any site"
              >
                <Textarea id="mk-origins" value={origins} onChange={(e) => setOrigins(e.target.value)} />
              </Field>
              <label htmlFor="mk-noorigin" className="flex items-center gap-2.5 font-semibold text-heading">
                <Switch id="mk-noorigin" checked={noOrigin} onCheckedChange={setNoOrigin} />
                Also from apps and scripts that name no site
              </label>
            </>
          ) : null}
          <Field label="Requests a minute" htmlFor="mk-rpm" hint={`Default ${DEFAULT_RPM[kind].toLocaleString('en-US')}`}>
            <Input id="mk-rpm" inputMode="numeric" value={rpm} onChange={(e) => setRpm(e.target.value)} placeholder={String(DEFAULT_RPM[kind])} />
          </Field>
          {create.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(create.error)}</p> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || create.isPending}>
              {create.isPending ? 'Making…' : 'Make key'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function UsageChart({ rows, scoped }: { rows: MapUsageRow[]; scoped: boolean }) {
  const [today] = useState(() => new Date())
  const days = useMemo(() => {
    const out: string[] = []
    const d = today
    for (let i = 13; i >= 0; i--) {
      const x = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate() - i))
      out.push(x.toISOString().slice(0, 10))
    }
    return out
  }, [today])
  const totals = days.map((day) =>
    GROUPS.map((g) => rows.filter((r) => r.day === day && g.classes.includes(r.class)).reduce((a, r) => a + r.count, 0)),
  )
  const max = Math.max(1, ...totals.map((t) => t.reduce((a, b) => a + b, 0)))
  const sum = totals.flat().reduce((a, b) => a + b, 0)
  const H = 120
  return (
    <Card aria-label="Requests a day" className="flex min-w-0 flex-[999_1_520px] flex-col gap-3 px-5 py-[18px]">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="m-0 text-base font-extrabold text-heading">Requests a day</h2>
        <span className="text-[13px] text-subtle">Last 14 days · {scoped ? "this project's keys" : 'all keys'} · {short(sum)}</span>
      </div>
      <svg
        viewBox="0 0 700 170"
        className="block h-[170px] w-full"
        role="img"
        aria-label={`Requests a day for the last 14 days, ${short(sum)} in all`}
      >
        <g stroke="#EEF2F4">
          <path d={`M44 ${140 - H}H700M44 ${140 - H / 2}H700M44 140H700`} />
        </g>
        <g fontFamily="inherit" fontSize="11" fill="#616B75">
          <text x="0" y={144 - H}>
            {short(max)}
          </text>
          <text x="30" y="144">
            0
          </text>
        </g>
        {days.map((day, i) => {
          const x = 56 + i * 46
          let y = 140
          return (
            <g key={day}>
              {totals[i]!.map((n, g) => {
                const h = (n / max) * H
                y -= h
                return <rect key={g} x={x} y={y} width="34" height={h} fill={GROUPS[g]!.colour} />
              })}
              <text x={x + 17} y="160" textAnchor="middle" fontSize="11" fill="#616B75">
                {Number(day.slice(8))}
              </text>
            </g>
          )
        })}
      </svg>
      <div className="flex flex-wrap gap-x-4 gap-y-1.5 text-xs text-foreground">
        {GROUPS.map((g) => (
          <span key={g.name} className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className="size-2.5" style={{ background: g.colour }} />
            {g.name}
          </span>
        ))}
      </div>
    </Card>
  )
}

/** On a project's page: its owners, and the ones no project has yet, to link or unlink. */
function ProjectOwners({ slug }: { slug: string }) {
  const owners = useMapOwners()
  const link = useLinkMapOwner()
  const list = (owners.data ?? []).filter((o) => o.project === slug || (!o.project && o.id !== 'maps'))
  return (
    <Card aria-label="Owners" className="flex max-w-[380px] flex-[1_1_300px] flex-col gap-2.5 px-5 py-[18px]">
      <h2 className="m-0 text-base font-extrabold text-heading">Owners</h2>
      <p className="m-0 text-[13px] text-subtle">
        A layer's id starts with its owner. Once an owner is linked to this project, its keys and layers show here and
        the project's devices may send it live values.
      </p>
      {owners.isSuccess && list.length === 0 ? (
        <p className="m-0 text-[13px] text-muted-foreground">No owner is linked, and none is free to link.</p>
      ) : null}
      <ul className="m-0 flex list-none flex-col p-0">
        {list.map((o) => (
          <li key={o.id} className="flex items-center gap-2.5 border-t border-divider py-2">
            <span className="min-w-0 flex-1">
              <span className="block font-semibold text-heading">{o.name}</span>
              <span className="block font-mono text-xs text-muted-foreground">
                {o.id}.*{o.project ? ' · linked' : ''}
              </span>
            </span>
            <Button
              variant="secondary"
              size="sm"
              disabled={link.isPending}
              onClick={() => link.mutate({ id: o.id, project: o.project ? '' : slug })}
            >
              {o.project ? 'Unlink' : 'Link'}
            </Button>
          </li>
        ))}
      </ul>
      {link.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(link.error)}</p> : null}
    </Card>
  )
}

function Owners() {
  const owners = useMapOwners()
  const projects = useProjects()
  const link = useLinkMapOwner()
  return (
    <Card aria-label="Owners" className="flex max-w-[380px] flex-[1_1_300px] flex-col gap-2.5 px-5 py-[18px]">
      <h2 className="m-0 text-base font-extrabold text-heading">Owners</h2>
      <p className="m-0 text-[13px] text-subtle">
        A layer's id starts with its owner. Linked to a Floor project, the owner's changes reach that project's realtime
        hub, and its devices may send live values.
      </p>
      <ul className="m-0 flex list-none flex-col p-0">
        {(owners.data ?? []).map((o) => (
          <li key={o.id} className="flex items-center gap-2.5 border-t border-divider py-2">
            <span className="min-w-0 flex-1">
              <span className="block font-semibold text-heading">{o.name}</span>
              <span className="block font-mono text-xs text-muted-foreground">{o.id}.*</span>
            </span>
            {o.id === 'maps' ? (
              <span className="text-[13px] text-muted-foreground">Platform</span>
            ) : (
              <Select
                aria-label={`Project for ${o.name}`}
                value={o.project ?? ''}
                onValueChange={(project) => link.mutate({ id: o.id, project })}
                className="min-w-36"
                options={[
                  { value: '', label: 'No project' },
                  ...(projects.data ?? []).map((p) => ({ value: p.slug, label: p.name })),
                ]}
              />
            )}
          </li>
        ))}
      </ul>
      {link.error ? <p className="m-0 text-[13px] text-destructive">{errorMessage(link.error)}</p> : null}
    </Card>
  )
}

export function MapKeysTab() {
  const slug = useProjectSlug()
  const allKeys = useMapKeys()
  const owners = useMapOwners()
  const usage = useMapUsage(14)
  const rotate = useRotateMapKey()
  const revoke = useRevokeMapKey()
  const [creating, setCreating] = useState(false)
  const [shown, setShown] = useState<MapKeySecret | null>(null)
  // Kept after the dialog closes, so its words stay put while it fades out.
  const [confirm, setConfirm] = useState<{ key: MapKey; action: 'rotate' | 'revoke' } | null>(null)
  const [confirming, setConfirming] = useState(false)
  const ask = (key: MapKey, action: 'rotate' | 'revoke') => {
    setConfirm({ key, action })
    setConfirming(true)
  }
  const [now] = useState(() => Date.now())
  // On a project's page: the keys of the owners linked to it, and only their usage.
  const mine = useMemo(() => (slug ? projectOwners(owners.data, slug) : null), [owners.data, slug])
  const keyData = useMemo(
    () => (mine ? (owners.data ? allKeys.data?.filter((k) => mine.has(k.owner)) : undefined) : allKeys.data),
    [allKeys.data, owners.data, mine],
  )
  const keys = { data: keyData, error: allKeys.error ?? (slug ? owners.error : null) }
  const usageRows = useMemo(() => {
    if (!slug) return usage.data ?? []
    const ids = new Set((keyData ?? []).map((k) => k.id))
    return (usage.data ?? []).filter((r) => ids.has(r.key))
  }, [usage.data, keyData, slug])
  const keyOwners = (owners.data ?? []).filter((o) => (mine ? mine.has(o.id) : true))
  const week = useMemo(() => {
    const since = new Date(now - 7 * 86_400_000).toISOString().slice(0, 10)
    const m = new Map<string, number>()
    for (const r of usageRows) if (r.day > since) m.set(r.key, (m.get(r.key) ?? 0) + r.count)
    return m
  }, [usageRows, now])
  const limited = useMemo(() => {
    const m = new Map<string, number>()
    for (const r of usageRows) m.set(r.key, (m.get(r.key) ?? 0) + r.limited)
    return m
  }, [usageRows])
  const grace = (keys.data ?? []).filter((k) => k.working && k.stops_at && new Date(k.stops_at).getTime() > now)

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <p className="m-0 max-w-[680px] text-subtle">
          Keys are what a product puts in its map's URLs. Each has its own rate; rotating one keeps the old secret working
          for a day.
        </p>
        <Button onClick={() => setCreating(true)}>New key</Button>
      </div>

      {grace.map((k) => (
        <div
          key={k.id}
          role="status"
          className="flex flex-wrap items-center gap-3 rounded-[10px] border border-warning-border bg-warning-bg px-4 py-3"
        >
          <TriangleAlertIcon className="size-[18px] text-warning" aria-hidden="true" />
          <span className="flex-[1_1_320px] text-warning-ink">
            The <b>{k.name}</b> key ({k.owner_name}) was rotated: its old secret ({k.prefix}) stops working in{' '}
            {hoursUntil(k.stops_at!)} hours.
            {k.last_used_at ? ` It was last used ${formatWhen(k.last_used_at)}.` : ''}
          </span>
        </div>
      ))}

      <Card aria-label="Keys" className="overflow-hidden">
        {keys.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(keys.error)}</p>
        ) : !keys.data ? (
          <p className="m-0 p-5 text-muted-foreground">Loading keys…</p>
        ) : keys.data.length === 0 ? (
          <p className="m-0 p-5 text-[13px] text-subtle">
            {slug
              ? "No map keys yet. Make one for the project's backend and one for its map."
              : "No map keys yet. Make one for each product's backend and map."}
          </p>
        ) : (
          <Table stackBelow={1000} className="text-[13px]">
            <TableHeader>
              <tr>
                <TableHead>Key</TableHead>
                <TableHead>Kind</TableHead>
                <TableHead>Works from</TableHead>
                <TableHead>Rate</TableHead>
                <TableHead>Last 7 days</TableHead>
                <TableHead>Last used</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {keys.data.map((k) => {
                const stopped = !k.working
                const stopping = k.working && k.stops_at
                const over = limited.get(k.id) ?? 0
                return (
                  <TableRow key={k.id} className={stopped ? 'bg-[#FBFCFC]' : undefined}>
                    <TableCell className="py-3">
                      <span className="font-bold text-heading">{k.name}</span>
                      {stopping ? <span className="text-muted-foreground"> (old secret)</span> : null}
                      <div className="text-muted-foreground">
                        {k.owner_name} · <span className="font-mono">{k.prefix}</span>
                      </div>
                    </TableCell>
                    <TableCell>
                      <Badge tone={kindTone[k.kind]}>{kindLabel[k.kind]}</Badge>
                    </TableCell>
                    <TableCell className="max-w-[240px] break-words">{sites(k)}</TableCell>
                    <TableCell>{k.rpm.toLocaleString('en-US')} a min</TableCell>
                    <TableCell>
                      <span className="text-heading">{short(week.get(k.id) ?? 0)}</span>
                      {stopped ? (
                        <div className="text-muted-foreground">stopped {k.stops_at ? formatWhen(k.stops_at) : ''}</div>
                      ) : stopping ? (
                        <div className="text-warning">stops in {hoursUntil(k.stops_at!)} h</div>
                      ) : over ? (
                        <div className="text-warning">{over.toLocaleString('en-US')} over its rate</div>
                      ) : null}
                    </TableCell>
                    <TableCell className="text-subtle">{k.last_used_at ? formatWhen(k.last_used_at) : 'never'}</TableCell>
                    <TableCell className="text-right whitespace-nowrap">
                      {k.working && !k.stops_at ? (
                        <span className="inline-flex gap-2">
                          <Button variant="secondary" size="sm" onClick={() => ask(k, 'rotate')}>
                            Rotate
                          </Button>
                          <Button variant="danger-outline" size="sm" onClick={() => ask(k, 'revoke')}>
                            Revoke
                          </Button>
                        </span>
                      ) : stopping ? (
                        <Button variant="danger-outline" size="sm" onClick={() => ask(k, 'revoke')}>
                          Stop now
                        </Button>
                      ) : null}
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Card>

      <div className="flex flex-wrap items-stretch gap-4">
        <UsageChart rows={usageRows} scoped={!!slug} />
        {slug ? <ProjectOwners slug={slug} /> : <Owners />}
      </div>

      <NewKeyDialog open={creating} owners={keyOwners} onOpenChange={setCreating} onCreated={setShown} />
      <Shown result={shown} onClose={() => setShown(null)} />
      <ConfirmDialog
        open={confirming}
        onOpenChange={setConfirming}
        destructive={confirm?.action === 'revoke'}
        title={
          confirm?.action === 'rotate'
            ? `Rotate the ${confirm.key.name} key (${confirm.key.owner_name})?`
            : `Stop the ${confirm?.key.name} key (${confirm?.key.owner_name}) now?`
        }
        description={
          confirm?.action === 'rotate'
            ? 'A new secret is made. The old one keeps working for 24 hours, so the product can be updated without a gap.'
            : 'Maps using it stop loading at once. This cannot be undone; a new key would be needed.'
        }
        confirmLabel={confirm?.action === 'rotate' ? 'Rotate' : 'Stop the key'}
        onConfirm={async () => {
          if (!confirm) return
          if (confirm.action === 'rotate') setShown(await rotate.mutateAsync(confirm.key.id))
          else await revoke.mutateAsync(confirm.key.id)
          setConfirming(false)
        }}
      />
    </div>
  )
}
