import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { CheckIcon, CopyIcon, PencilIcon, PlusIcon } from 'lucide-react'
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
import { Button } from '@/components/ui/button'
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
  type DeviceTypeDetail,
  type TypeChange,
  type TypeCheck,
  api,
  errorMessage,
} from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatWhen } from '@/lib/utils'

const typesKey = (slug: string) => ['projects', slug, 'device-types'] as const
const typeKey = (slug: string, kind: string) => ['projects', slug, 'device-types', kind] as const

const count = new Intl.NumberFormat('en-GB')

function ChangeBadge({ change }: { change: TypeChange }) {
  if (change === 'breaking') return <Badge tone="warning">breaking</Badge>
  if (change === 'first') return <Badge tone="neutral">first</Badge>
  return <Badge tone="success">compatible</Badge>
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
  const now = new Map(d.now.map((n) => [n.field, n]))
  const every = def.settings.find((s) => s.name === 'report_every')
  const everySecs = typeof every?.default === 'string' ? every.default : null
  const shown = allVersions ? d.versions : d.versions.slice(0, 3)
  const behind = d.versions.slice(1).reduce((n, v) => n + v.devices, 0)
  const lastBreaking = d.versions.find((v) => v.change === 'breaking')

  const rules = d.now.length
  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <Card aria-labelledby="ty-fields" className="gap-0 p-0">
          <CardHeader className="border-b border-divider px-5 py-3.5">
            <CardTitle id="ty-fields">Telemetry fields</CardTitle>
            <span className="text-[13px] text-muted-foreground">
              {plural(def.telemetry.length, 'field')}
              {everySecs ? ` · every ${everySecs.replace(/(\d)([a-z])/, '$1 $2')} by default` : ''}
            </span>
          </CardHeader>
          {def.telemetry.length === 0 ? (
            <p className="m-0 px-5 py-4 text-muted-foreground">This type reports no telemetry.</p>
          ) : (
            <Table stackBelow={720}>
              <TableHeader>
                <TableRow>
                  <TableHead>Field</TableHead>
                  <TableHead>Unit</TableHead>
                  <TableHead>Type</TableHead>
                  <TableHead>Expected</TableHead>
                  <TableHead>Fleet median now</TableHead>
                  <TableHead className="text-right">
                    <span className="sr-only">Reporting</span>
                  </TableHead>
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
                      <TableCell className="max-w-[300px]">{expected(f)}</TableCell>
                      <TableCell className="tabular-nums">{n ? withUnit(n.median, f.unit) : <span className="text-muted-foreground">No reports yet</span>}</TableCell>
                      <TableCell className="text-right text-muted-foreground tabular-nums">{n ? `${count.format(n.devices)} report` : ''}</TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
          )}
        </Card>

        <Card aria-labelledby="ty-settings" className="gap-0 p-0">
          <CardHeader className="border-b border-divider px-5 py-3.5">
            <CardTitle id="ty-settings">Settings</CardTitle>
            <span className="text-[13px] text-muted-foreground">{plural(def.settings.length, 'setting')}</span>
          </CardHeader>
          {def.settings.length === 0 ? (
            <p className="m-0 px-5 py-4 text-muted-foreground">Nothing to set.</p>
          ) : (
            <Table stackBelow={520}>
              <TableHeader>
                <TableRow>
                  <TableHead>Setting</TableHead>
                  <TableHead>Type</TableHead>
                  <TableHead>Default</TableHead>
                  <TableHead>Allowed</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {def.settings.map((st) => (
                  <TableRow key={st.name}>
                    <TableCell className="font-mono text-heading">{st.name}</TableCell>
                    <TableCell className="font-mono text-muted-foreground">{st.type}</TableCell>
                    <TableCell>{settingDefault(st)}</TableCell>
                    <TableCell>{settingAllowed(st)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>

        <Card aria-labelledby="ty-commands" className="gap-0 p-0">
          <CardHeader className="border-b border-divider px-5 py-3.5">
            <CardTitle id="ty-commands">Commands</CardTitle>
            <span className="text-[13px] text-muted-foreground">{plural(def.commands.length, 'command')}</span>
          </CardHeader>
          {def.commands.length === 0 ? (
            <p className="m-0 px-5 py-4 text-muted-foreground">Takes no commands.</p>
          ) : (
            <Table stackBelow={520}>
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
                    <TableCell className="font-mono text-[12.5px]">{c.args.length ? c.args.map(argText).join(', ') : <span className="text-faint">—</span>}</TableCell>
                    <TableCell>{c.timeout_secs ? secs(c.timeout_secs) : '30 s'}</TableCell>
                    <TableCell className="text-muted-foreground">
                      {[
                        c.retries ? `Retries ${c.retries === 1 ? 'once' : c.retries === 2 ? 'twice' : `${c.retries} times`}` : null,
                        c.confirm ? 'Asks you to confirm' : null,
                        c.note ?? null,
                      ]
                        .filter(Boolean)
                        .join(' · ') || ''}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>

        <TypePositionCard key={def.version} slug={slug} kind={d.slug} fields={def.telemetry} />
      </div>

      <aside aria-label="About this type" className="flex min-w-0 flex-[1_1_280px] flex-col gap-7 text-[14px] lg:max-w-[340px] lg:border-l lg:border-divider lg:pl-8">
        <section aria-labelledby="ty-file" className="flex flex-col gap-2.5">
          <h2 id="ty-file" className="m-0 text-[12px] font-medium text-faint">
            Type file
          </h2>
          <div className="overflow-hidden rounded-xl border border-border bg-inner">
            <div className="flex items-center justify-between border-b border-divider py-1.5 pr-1.5 pl-3.5">
              <span className="font-mono text-[12.5px] text-heading">types/{d.slug}.toml</span>
              <CopyButton text={d.source} label={`types/${d.slug}.toml`} />
            </div>
            <ScrollArea className="[&>[data-slot=scroll-area-viewport]]:max-h-[420px]">
              <pre className="m-0 px-3.5 py-3 font-mono text-[12.5px] leading-[1.6] [overflow-wrap:anywhere] whitespace-pre-wrap text-heading">
                <Toml source={d.source} />
              </pre>
            </ScrollArea>
          </div>
          <div className="flex items-center gap-2">
            <Button size="sm" variant="secondary" onClick={() => setEditing(true)}>
              <PencilIcon />
              Edit
            </Button>
          </div>
        </section>

        <section aria-labelledby="ty-history" className="flex flex-col">
          <div className="mb-1.5 flex items-center justify-between">
            <h2 id="ty-history" className="m-0 text-[12px] font-medium text-faint">
              Version history
            </h2>
            {d.versions.length > 3 ? (
              <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-[12.5px] text-muted-foreground hover:text-ink" onClick={() => setAllVersions((v) => !v)}>
                {allVersions ? 'Show 3' : `All ${d.versions.length}`}
              </button>
            ) : null}
          </div>
          <ol className="m-0 flex list-none flex-col gap-3 p-0">
            {shown.map((v) => (
              <li key={v.version} className="flex gap-3">
                <span className="w-7 shrink-0 font-mono text-[13px] text-muted-foreground">v{v.version}</span>
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-1.5 text-heading">
                    {v.changes.join('. ') || 'Published'}
                    {v.change === 'breaking' ? <ChangeBadge change={v.change} /> : null}
                  </div>
                  <div className="text-[13px] text-muted-foreground">
                    {formatWhen(v.published_at)} · {v.published_by.split('@')[0]}
                    {v.version > 1 ? (
                      <>
                        {' · '}
                        <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-[13px] text-muted-foreground underline-offset-2 hover:text-ink hover:underline" onClick={() => setCompare(v.version)}>
                          Compare
                        </button>
                      </>
                    ) : null}
                  </div>
                </div>
              </li>
            ))}
          </ol>
          {behind > 0 ? (
            <p className="m-0 mt-3 text-[13px] text-muted-foreground">
              {count.format(behind)} {behind === 1 ? 'device speaks' : 'devices speak'} an older version.
              {lastBreaking ? ' Renamed fields are read under their new name while they update.' : ' Every change since was compatible.'}
            </p>
          ) : null}
          {d.devices_unversioned > 0 ? (
            <p className="m-0 mt-2 text-[13px] text-muted-foreground">
              {count.format(d.devices_unversioned)} haven't said which version they speak (<span className="font-mono">v</span> in their telemetry).
            </p>
          ) : null}
        </section>

        <section aria-labelledby="ty-used" className="flex flex-col">
          <h2 id="ty-used" className="m-0 mb-1.5 text-[12px] font-medium text-faint">
            Used by
          </h2>
          <dl className="m-0">
            <div className="flex min-h-8 items-baseline gap-3 py-1">
              <dt className="w-[96px] shrink-0 text-muted-foreground">Devices</dt>
              <dd className="m-0">
                <Link to={`${paths.devices(slug)}?type=${encodeURIComponent(d.slug)}`} className="text-foreground">
                  {plural(d.devices, 'device')}
                </Link>
              </dd>
            </div>
            <div className="flex min-h-8 items-baseline gap-3 py-1">
              <dt className="w-[96px] shrink-0 text-muted-foreground">Reporting</dt>
              <dd className="m-0">{rules ? `${plural(rules, 'field')} with readings now` : 'No readings yet'}</dd>
            </div>
          </dl>
        </section>

        {d.devices === 0 ? (
          <section className="flex flex-col gap-2">
            <h2 className="m-0 text-[12px] font-medium text-faint">Danger zone</h2>
            <p className="m-0 text-muted-foreground">No device is this type, so deleting it changes nothing else.</p>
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
                Delete type
              </Button>
            </div>
          </section>
        ) : null}
      </aside>

      {editing ? <EditDialog detail={d} onClose={() => setEditing(false)} /> : null}
      {compare ? <CompareDialog kind={d.slug} from={compare - 1} to={compare} onClose={() => setCompare(null)} /> : null}
    </div>
  )
}

/** A light TOML highlighter for the type file: tables, strings, numbers, comments. */
function Toml({ source }: { source: string }) {
  return (
    <>
      {source.split('\n').map((line, i) => {
        const t = line.trim()
        let el: React.ReactNode
        if (t.startsWith('#')) el = <span className="text-faint">{line}</span>
        else if (/^\[.*\]$/.test(t)) el = <span className="text-violet">{line}</span>
        else {
          const parts = line.split(/("(?:[^"\\]|\\.)*"|-?\b\d+(?:\.\d+)?\b)/)
          el = parts.map((p, k) =>
            k % 2 === 0 ? p : p.startsWith('"') ? <span key={k} className="text-success">{p}</span> : <span key={k} className="text-warning">{p}</span>,
          )
        }
        return (
          <span key={i}>
            {el}
            {'\n'}
          </span>
        )
      })}
    </>
  )
}

/** Device types: what each kind of device reports, what you can set and the commands it takes. */
export function Types() {
  const slug = useProjectSlug() ?? ''
  const { kind } = useParams()
  const types = useQuery({ queryKey: typesKey(slug), queryFn: () => api.deviceTypes(slug) })
  const [creating, setCreating] = useState(false)
  const list = types.data ?? []
  const selected = kind ?? list[0]?.slug

  return (
    <div className="flex flex-col gap-5">
      <PageHeader
        title="Types"
        description="What each kind of device reports, what Floor can set on it, and the commands it takes. One TOML file per type."
        actions={
          <Button onClick={() => setCreating(true)}>
            <PlusIcon aria-hidden="true" />
            Write a type
          </Button>
        }
      />
      {types.error ? (
        <Alert tone="danger">{errorMessage(types.error)}</Alert>
      ) : types.isPending ? (
        <div className="h-40 animate-pulse rounded-xl bg-muted" />
      ) : list.length === 0 ? (
        <Card className="items-start gap-3 p-6">
          <h2 className="m-0 text-[17px] font-medium text-heading">No device types yet</h2>
          <p className="m-0 max-w-[560px] text-muted-foreground">
            Write one for each kind of device you make. Its telemetry gets stored, charted and checked by rules; its settings and commands get typed controls.
          </p>
          <Button onClick={() => setCreating(true)}>Write the first type</Button>
        </Card>
      ) : (
        <>
          <nav aria-label="Device types" className="flex flex-wrap gap-2">
            {list.map((t) => (
              <Link
                key={t.slug}
                to={paths.type(slug, t.slug)}
                aria-current={t.slug === selected ? 'page' : undefined}
                title={`${t.name} · v${t.version}`}
                className={cn(
                  'flex h-8 items-center gap-2 rounded-full border px-3.5 font-mono text-[13px] no-underline transition-colors',
                  t.slug === selected ? 'border-border-strong bg-muted text-ink' : 'border-border text-muted-foreground hover:text-ink',
                )}
              >
                {t.slug}
                <span className="text-faint tabular-nums">{count.format(t.devices)}</span>
              </Link>
            ))}
          </nav>
          {selected ? <Detail key={selected} kind={selected} /> : null}
        </>
      )}
      {creating ? <EditDialog onClose={() => setCreating(false)} /> : null}
    </div>
  )
}
