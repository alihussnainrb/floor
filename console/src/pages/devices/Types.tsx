import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CheckIcon, CopyIcon, PlusIcon } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import {
  argText,
  expected,
  lineDiff,
  secs,
  settingAllowed,
  settingDefault,
  withUnit,
} from '@/components/devices/typeText'
import { TypePositionCard } from '@/components/devices/PositionCards'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button, buttonVariants } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import {
  type DeviceType,
  type DeviceTypeDetail,
  type TypeChange,
  type TypeCheck,
  api,
  errorMessage,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import { useDevices } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatDate } from '@/lib/utils'

const typesKey = (slug: string) => ['projects', slug, 'device-types'] as const
const typeKey = (slug: string, kind: string) => ['projects', slug, 'device-types', kind] as const

const count = new Intl.NumberFormat('en-GB')

function ChangeBadge({ change }: { change: TypeChange }) {
  if (change === 'breaking') return <Badge tone="warning">breaking</Badge>
  if (change === 'first') return <Badge tone="neutral">first</Badge>
  return <Badge tone="success">compatible</Badge>
}

function Chip({ children, mono }: { children: React.ReactNode; mono?: boolean }) {
  return (
    <span
      className={cn(
        'inline-flex items-center rounded-md bg-muted px-2 py-0.5 text-[13px] text-foreground',
        mono && 'font-mono text-[12.5px]',
      )}
    >
      {children}
    </span>
  )
}

function TypeCard({ t, total, selected }: { t: DeviceType; total: number; selected: boolean }) {
  const slug = useProjectSlug() ?? ''
  const share = total > 0 ? Math.min(1, t.devices / total) : 0
  return (
    <Link
      to={paths.type(slug, t.slug)}
      aria-current={selected ? 'page' : undefined}
      className={cn(
        'flex flex-col gap-2 rounded-2xl border p-4 text-foreground no-underline transition-colors',
        selected ? 'border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] bg-shell' : 'border-border bg-card hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)]',
      )}
    >
      <span className="flex items-start justify-between gap-2">
        <span className="font-medium text-heading">{t.name}</span>
        <span className="shrink-0 rounded-md bg-muted px-1.5 py-0.5 font-mono text-[11.5px] text-muted-foreground">
          definition v{t.version}
        </span>
      </span>
      <span className="flex items-baseline gap-1.5">
        <span className="text-[26px] font-medium tracking-[-0.02em] text-heading">{count.format(t.devices)}</span>
        <span className="text-muted-foreground">devices</span>
      </span>
      <span className="h-1 overflow-hidden rounded-full bg-active" aria-hidden="true">
        <span className="block h-full rounded-full bg-heading" style={{ width: `${share * 100}%` }} />
      </span>
      {t.description ? <span className="text-[14px] text-muted-foreground">{t.description}</span> : null}
      <span className="text-[14px] text-muted-foreground">
        {plural(t.fields, 'field')} · {plural(t.settings, 'setting')} · {plural(t.commands, 'command')}
      </span>
    </Link>
  )
}

function plural(n: number, word: string) {
  return `${n} ${word}${n === 1 ? '' : 's'}`
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <button
      type="button"
      aria-label={`Copy ${label}`}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(text)
          setCopied(true)
          setTimeout(() => setCopied(false), 2000)
        } catch {
          // clipboard blocked: the text is selectable
        }
      }}
      className="flex size-7 cursor-pointer items-center justify-center rounded-md bg-card text-muted-foreground hover:text-heading"
    >
      {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
    </button>
  )
}

function Diff({ a, b }: { a: string; b: string }) {
  const lines = useMemo(() => lineDiff(a, b), [a, b])
  return (
    <ScrollArea className="rounded-xl bg-inner [&>[data-slot=scroll-area-viewport]]:max-h-[420px]">
      <pre className="m-0 p-3 font-mono text-[12.5px] leading-[1.55] [overflow-wrap:anywhere] whitespace-pre-wrap">
        {lines.map((l, i) => (
          <div
            key={i}
            className={cn(
              l.kind === '-' && 'bg-destructive-bg text-destructive',
              l.kind === '+' && 'bg-success-bg text-success',
            )}
          >
            {l.kind === ' ' ? '  ' : `${l.kind} `}
            {l.text}
          </div>
        ))}
      </pre>
    </ScrollArea>
  )
}

function CompareDialog({
  kind,
  from,
  to,
  onClose,
}: {
  kind: string
  from: number
  to: number
  onClose: () => void
}) {
  const slug = useProjectSlug() ?? ''
  const a = useQuery({ queryKey: [...typeKey(slug, kind), 'v', from], queryFn: () => api.deviceTypeSource(slug, kind, from) })
  const b = useQuery({ queryKey: [...typeKey(slug, kind), 'v', to], queryFn: () => api.deviceTypeSource(slug, kind, to) })
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[720px]">
        <DialogHeader>
          <DialogTitle>
            v{from} → v{to}
          </DialogTitle>
          <DialogDescription>types/{kind}.toml, as each version was published.</DialogDescription>
        </DialogHeader>
        {a.error || b.error ? (
          <Alert tone="danger">{errorMessage(a.error ?? b.error)}</Alert>
        ) : a.data && b.data ? (
          <Diff a={a.data.source} b={b.data.source} />
        ) : (
          <p className="m-0 text-muted-foreground">Loading…</p>
        )}
      </DialogContent>
    </Dialog>
  )
}

const TEMPLATE = (name: string) => `name = "${name}"
version = 1
description = ""

[telemetry.temp_c]
unit = "°C"
type = "float"
expect = [-5, 70]

[settings.report_every]
type = "duration"
default = "300s"
range = ["30s", "1h"]

[commands.reboot]
args = ["delay_s: int 0..600"]
timeout = "5m"
confirm = true
`

/** Write or change a type file; Floor checks it as you go and publishes it as the next version. */
function EditDialog({
  detail,
  onClose,
}: {
  /** None for a new type. */
  detail?: DeviceTypeDetail
  onClose: () => void
}) {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const navigate = useNavigate()
  const [kind, setKind] = useState(detail?.slug ?? '')
  const [source, setSource] = useState(() =>
    detail
      ? detail.source.replace(/^version\s*=\s*\d+/m, `version = ${detail.definition.version + 1}`)
      : TEMPLATE('New type'),
  )
  const [checked, setChecked] = useState<{ key: string; check: TypeCheck | null; problem: string | null } | null>(null)
  const kindOk = /^[a-z0-9][a-z0-9-]{0,39}$/.test(kind)
  const key = `${kind}\n${source}`

  useEffect(() => {
    if (!kindOk) return
    let live = true
    const t = setTimeout(() => {
      api
        .checkDeviceType(slug, kind, source)
        .then((c) => live && setChecked({ key, check: c, problem: null }))
        .catch((e) => live && setChecked({ key, check: null, problem: errorMessage(e) }))
    }, 400)
    return () => {
      live = false
      clearTimeout(t)
    }
  }, [slug, kind, source, kindOk, key])

  const fresh = checked?.key === key ? checked : null
  const check = kindOk ? (fresh?.check ?? null) : null
  const problem = !kindOk ? (kind ? 'Names are a-z, 0-9 and -, like controller-v3.' : null) : (fresh?.problem ?? null)

  const publish = useMutation({
    mutationFn: () => api.publishDeviceType(slug, kind, source),
    onSuccess: async (d) => {
      await qc.invalidateQueries({ queryKey: typesKey(slug) })
      qc.setQueryData(typeKey(slug, d.slug), d)
      onClose()
      navigate(paths.type(slug, d.slug))
    },
    meta: { success: (d) => `Published ${(d as DeviceTypeDetail).definition.name} v${(d as DeviceTypeDetail).definition.version}` },
  })

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[760px]">
        <DialogHeader>
          <DialogTitle>{detail ? `Edit ${detail.definition.name}` : 'New device type'}</DialogTitle>
          <DialogDescription>
            Fields the device reports, settings Floor can set and commands it takes. Publishing makes
            version {check?.definition.version ?? (detail ? detail.definition.version + 1 : 1)}; earlier
            versions stay as they were.
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={(e) => {
            e.preventDefault()
            if (check) publish.mutate()
          }}
        >
          {detail ? null : (
            <Field label="File name" htmlFor="type-slug" hint="types/<name>.toml, and what devices' type is set to.">
              <Input
                id="type-slug"
                value={kind}
                maxLength={40}
                placeholder="controller-v3"
                onChange={(e) => setKind(e.target.value.toLowerCase())}
              />
            </Field>
          )}
          <Field label={`types/${kind || '…'}.toml`} htmlFor="type-source">
            <Textarea
              id="type-source"
              value={source}
              spellCheck={false}
              rows={16}
              onChange={(e) => setSource(e.target.value)}
              className="font-mono text-[13px] leading-[1.55]"
            />
          </Field>
          {problem ? (
            <Alert tone="danger">{problem}</Alert>
          ) : check ? (
            <div className="flex flex-col gap-1.5 rounded-xl border border-border bg-inner p-3 text-[14px]">
              <span className="flex flex-wrap items-center gap-2">
                <ChangeBadge change={check.change} />
                <span className="font-mono text-[12.5px] text-muted-foreground">
                  {detail ? `v${detail.definition.version} → v${check.definition.version}` : 'v1'}
                </span>
              </span>
              <ul className="m-0 pl-5">
                {check.changes.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
              {check.change === 'breaking' && check.devices_behind > 0 ? (
                <span className="text-warning">
                  {count.format(check.devices_behind)} devices still speak the old version. Fields renamed
                  with renamed_from keep being read; removed ones stop being stored.
                </span>
              ) : null}
            </div>
          ) : null}
          {publish.error ? <Alert tone="danger">{errorMessage(publish.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={!check || publish.isPending}>
              {publish.isPending ? 'Publishing…' : `Publish v${check?.definition.version ?? ''}`}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function Detail({ kind }: { kind: string }) {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const navigate = useNavigate()
  const confirm = useConfirm()
  const q = useQuery({ queryKey: typeKey(slug, kind), queryFn: () => api.deviceType(slug, kind) })
  const [editing, setEditing] = useState(false)
  const [compare, setCompare] = useState<number | null>(null)
  const [allVersions, setAllVersions] = useState(false)
  if (q.error) return <Alert tone="danger">{errorMessage(q.error)}</Alert>
  if (!q.data) return <p className="m-0 text-muted-foreground">Loading {kind}…</p>
  const d = q.data
  const def = d.definition
  const current = d.versions[0]
  const now = new Map(d.now.map((n) => [n.field, n]))
  const every = def.settings.find((s) => s.name === 'report_every')
  const everySecs = typeof every?.default === 'string' ? every.default : null
  const shown = allVersions ? d.versions : d.versions.slice(0, 3)
  const behind = d.versions.slice(1).reduce((n, v) => n + v.devices, 0)
  const lastBreaking = d.versions.find((v) => v.change === 'breaking')

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="flex flex-col gap-1.5">
          <h2 className="m-0 text-[17px] font-medium text-heading">
            {def.name} · definition v{def.version}
          </h2>
          <span className="flex flex-wrap gap-1.5">
            <Chip mono>types/{d.slug}.toml</Chip>
            {current ? (
              <Chip>
                Published {formatDate(current.published_at)} by {current.published_by}
              </Chip>
            ) : null}
            <Chip>{count.format(d.devices)} devices</Chip>
          </span>
        </div>
        <div className="flex flex-wrap gap-2">
          <Link
            to={`${paths.devices(slug)}?type=${encodeURIComponent(d.slug)}`}
            className={buttonVariants({ variant: 'secondary' }) + ' no-underline'}
          >
            View devices
          </Link>
          <Button variant="secondary" onClick={() => setEditing(true)}>
            Edit definition
          </Button>
        </div>
      </div>

      <Card aria-labelledby="ty-fields">
        <CardHeader>
          <CardTitle id="ty-fields">Telemetry fields</CardTitle>
          <span className="text-[13px] text-muted-foreground">
            {plural(def.telemetry.length, 'field')} · stored per report
            {everySecs ? `, every ${everySecs.replace(/(\d)([a-z])/, '$1 $2')} by default` : ''}
          </span>
        </CardHeader>
        <div className="rounded-xl bg-card">
          {def.telemetry.length === 0 ? (
            <p className="m-0 p-4 text-muted-foreground">This type reports no telemetry.</p>
          ) : (
            <Table stackBelow={720}>
              <TableHeader>
                <TableRow>
                  <TableHead>Field</TableHead>
                  <TableHead>Unit</TableHead>
                  <TableHead>Type</TableHead>
                  <TableHead>Expected</TableHead>
                  <TableHead>Fleet median now</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {def.telemetry.map((f) => {
                  const n = now.get(f.name)
                  return (
                    <TableRow key={f.name}>
                      <TableCell className="font-mono text-heading">{f.name}</TableCell>
                      <TableCell>{f.unit ?? '—'}</TableCell>
                      <TableCell className="font-mono text-muted-foreground">{f.type}</TableCell>
                      <TableCell className="max-w-[360px]">{expected(f)}</TableCell>
                      <TableCell>{n ? withUnit(n.median, f.unit) : <span className="text-muted-foreground">No reports yet</span>}</TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
          )}
        </div>
      </Card>

      <TypePositionCard key={def.version} slug={slug} kind={d.slug} fields={def.telemetry} />

      <div className="grid gap-4 lg:grid-cols-2">
        <Card aria-labelledby="ty-settings">
          <CardHeader>
            <CardTitle id="ty-settings">Settings</CardTitle>
            <span className="text-[13px] text-muted-foreground">Asked for and reported back</span>
          </CardHeader>
          <div className="rounded-xl bg-card">
            {def.settings.length === 0 ? (
              <p className="m-0 p-4 text-muted-foreground">Nothing to set.</p>
            ) : (
              <Table stackBelow={460}>
                <TableHeader>
                  <TableRow>
                    <TableHead>Setting</TableHead>
                    <TableHead>Type</TableHead>
                    <TableHead>Default</TableHead>
                    <TableHead>Allowed</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {def.settings.map((s) => (
                    <TableRow key={s.name}>
                      <TableCell className="font-mono text-heading">{s.name}</TableCell>
                      <TableCell className="font-mono text-muted-foreground">{s.type}</TableCell>
                      <TableCell>{settingDefault(s)}</TableCell>
                      <TableCell>{settingAllowed(s)}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </div>
        </Card>
        <Card aria-labelledby="ty-commands">
          <CardHeader>
            <CardTitle id="ty-commands">Commands</CardTitle>
            <span className="text-[13px] text-muted-foreground">{plural(def.commands.length, 'command')}</span>
          </CardHeader>
          <div className="rounded-xl bg-card">
            {def.commands.length === 0 ? (
              <p className="m-0 p-4 text-muted-foreground">Takes no commands.</p>
            ) : (
              <Table stackBelow={460}>
                <TableHeader>
                  <TableRow>
                    <TableHead>Command</TableHead>
                    <TableHead>Args</TableHead>
                    <TableHead>Timeout</TableHead>
                    <TableHead>Notes</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {def.commands.map((c) => (
                    <TableRow key={c.name}>
                      <TableCell className="font-mono text-heading">{c.name}</TableCell>
                      <TableCell className="font-mono text-[12.5px] text-muted-foreground">
                        {c.args.length ? c.args.map(argText).join(', ') : 'none'}
                      </TableCell>
                      <TableCell>{c.timeout_secs ? secs(c.timeout_secs) : '30 s'}</TableCell>
                      <TableCell>
                        {[
                          c.retries ? `Retries ${c.retries === 1 ? 'once' : c.retries === 2 ? 'twice' : `${c.retries} times`}, then marks failed` : null,
                          c.confirm ? 'Asks you to confirm first' : null,
                          c.note ?? null,
                        ]
                          .filter(Boolean)
                          .join('. ') || '—'}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </div>
        </Card>
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <Card aria-labelledby="ty-file">
          <CardHeader>
            <CardTitle id="ty-file">Type file</CardTitle>
            <span className="flex items-center gap-2">
              <span className="font-mono text-[12.5px] text-muted-foreground">types/{d.slug}.toml</span>
              <CopyButton text={d.source} label={`types/${d.slug}.toml`} />
            </span>
          </CardHeader>
          <div className="flex flex-col gap-2 rounded-xl bg-card p-3">
            <ScrollArea className="rounded-lg bg-inner [&>[data-slot=scroll-area-viewport]]:max-h-[360px]">
              <pre className="m-0 p-3 font-mono text-[12.5px] leading-[1.55] [overflow-wrap:anywhere] whitespace-pre-wrap text-heading">
                {d.source}
              </pre>
            </ScrollArea>
            <p className="m-0 text-[13px] text-muted-foreground">
              Keep it in your repo. Edit definition publishes the next version after Floor checks it;
              published versions never change.
            </p>
          </div>
        </Card>
        <Card aria-labelledby="ty-history">
          <CardHeader>
            <CardTitle id="ty-history">Version history</CardTitle>
            {d.versions.length > 3 ? (
              <button
                type="button"
                className="cursor-pointer text-[13px] text-muted-foreground underline-offset-2 hover:underline"
                onClick={() => setAllVersions((v) => !v)}
              >
                {allVersions ? 'Show 3' : `3 of ${d.versions.length} shown`}
              </button>
            ) : (
              <span className="text-[13px] text-muted-foreground">{plural(d.versions.length, 'version')}</span>
            )}
          </CardHeader>
          <div className="flex flex-col rounded-xl bg-card">
            {shown.map((v, i) => (
              <div key={v.version} className={cn('flex flex-col gap-2 p-4', i > 0 && 'border-t border-border')}>
                <span className="flex flex-wrap items-center gap-2">
                  <span className="font-medium text-heading">v{v.version}</span>
                  <ChangeBadge change={v.change} />
                  {v.version === def.version ? <Badge tone="neutral">current</Badge> : null}
                </span>
                <p className="m-0 text-[14px]">
                  {v.changes.join('. ')}. Published {formatDate(v.published_at)} by {v.published_by}.
                </p>
                <span className="flex flex-wrap items-center justify-between gap-2">
                  <Chip>{plural(v.devices, 'device')}</Chip>
                  {v.version > 1 ? (
                    <Button size="sm" variant="secondary" onClick={() => setCompare(v.version)}>
                      Compare with v{v.version - 1}
                    </Button>
                  ) : null}
                </span>
              </div>
            ))}
            {behind > 0 ? (
              <p className="m-0 border-t border-border p-4 text-[13px] text-muted-foreground">
                {count.format(behind)} {behind === 1 ? 'device speaks' : 'devices speak'} an older version.
                {lastBreaking
                  ? ' Fields renamed with renamed_from are read under their new name, so nothing is lost while they update.'
                  : ' Every change since was compatible, so they fit as they are.'}
              </p>
            ) : null}
            {d.devices_unversioned > 0 ? (
              <p className="m-0 border-t border-border p-4 text-[13px] text-muted-foreground">
                {count.format(d.devices_unversioned)} haven't said which version they speak. Devices
                send it as <span className="font-mono">v</span> in their telemetry.
              </p>
            ) : null}
          </div>
        </Card>
      </div>

      {d.devices === 0 ? (
        <div>
          <Button
            variant="danger-outline"
            size="sm"
            onClick={() =>
              confirm({
                title: `Delete ${def.name}?`,
                description: 'Every version goes. No device is this type, so nothing else changes.',
                confirmLabel: 'Delete type',
                destructive: true,
                onConfirm: async () => {
                  await api.deleteDeviceType(slug, d.slug)
                  await qc.invalidateQueries({ queryKey: typesKey(slug) })
                  navigate(paths.types(slug))
                },
              })
            }
          >
            Delete this type
          </Button>
        </div>
      ) : null}

      {editing ? <EditDialog detail={d} onClose={() => setEditing(false)} /> : null}
      {compare ? <CompareDialog kind={d.slug} from={compare - 1} to={compare} onClose={() => setCompare(null)} /> : null}
    </div>
  )
}

/** Device types: what each kind of device reports, what you can set and the commands it takes. */
export function Types() {
  const slug = useProjectSlug() ?? ''
  const { kind } = useParams()
  const types = useQuery({ queryKey: typesKey(slug), queryFn: () => api.deviceTypes(slug) })
  const devices = useDevices(true, slug)
  const [creating, setCreating] = useState(false)
  const total = (devices.data ?? []).filter((d) => d.project === slug && d.status !== 'revoked').length
  const list = types.data ?? []
  const selected = kind ?? list[0]?.slug
  const top = list[0]

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title={
          top && top.devices > 0
            ? `${top.name} runs ${count.format(top.devices)} of your ${count.format(Math.max(total, top.devices))} devices`
            : 'Device types'
        }
        description={`${list.length ? `${plural(list.length, 'device type')}. ` : ''}A type says what a device reports, what you can set and which commands it takes. Each change is a new version.`}
        actions={
          <Button variant="secondary" onClick={() => setCreating(true)}>
            <PlusIcon className="size-4" aria-hidden="true" />
            New type
          </Button>
        }
      />
      {types.error ? (
        <Alert tone="danger">{errorMessage(types.error)}</Alert>
      ) : types.isPending ? (
        <p className="m-0 text-muted-foreground">Loading types…</p>
      ) : list.length === 0 ? (
        <Card className="items-start gap-3 p-6">
          <h2 className="m-0 text-[17px] font-medium text-heading">No device types yet</h2>
          <p className="m-0 max-w-[560px] text-muted-foreground">
            Write one for each kind of device you make. Its telemetry gets stored, charted and checked by
            rules; its settings and commands get typed controls.
          </p>
          <Button onClick={() => setCreating(true)}>Write the first type</Button>
        </Card>
      ) : (
        <>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-3">
            {list.map((t) => (
              <TypeCard key={t.slug} t={t} total={total} selected={t.slug === selected} />
            ))}
          </div>
          {selected ? <Detail key={selected} kind={selected} /> : null}
        </>
      )}
      {creating ? <EditDialog onClose={() => setCreating(false)} /> : null}
    </div>
  )
}
