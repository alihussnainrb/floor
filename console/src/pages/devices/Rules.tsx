import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  BellIcon,
  CheckIcon,
  CopyIcon,
  DiamondIcon,
  EllipsisIcon,
  LayersIcon,
  MapIcon,
  MessageCircleIcon,
  PencilIcon,
  PlusIcon,
  WebhookIcon,
  ZapIcon,
} from 'lucide-react'
import { useEffect, useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'

import { useConfirm } from '@/components/Confirm'
import { lineDiff, secs } from '@/components/devices/typeText'
import { Toml } from '@/components/code/Toml'
import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input, Textarea } from '@/components/ui/input'
import { ScrollArea } from '@/components/ui/scroll-area'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import {
  type AlertSeverity,
  type CompareOp,
  type Geofence,
  type RuleAction,
  type RuleChecked,
  type RuleDefinition,
  type RuleDetail,
  type RuleFiring,
  type TelemetryCatalog,
  api,
  errorMessage,
} from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatDateTime, formatTime, formatWhen } from '@/lib/utils'

const rulesKey = (slug: string) => ['projects', slug, 'rules'] as const
const ruleKey = (slug: string, name: string) => ['projects', slug, 'rules', name] as const
const catalogKey = (slug: string) => ['projects', slug, 'telemetry', 'catalog'] as const

const count = new Intl.NumberFormat('en-GB')
const compact = new Intl.NumberFormat('en-GB', { notation: 'compact', maximumFractionDigits: 2 })

const OPS: { value: CompareOp; label: string; sym: string; words: string }[] = [
  { value: 'lt', label: 'below', sym: '<', words: 'below' },
  { value: 'gt', label: 'above', sym: '>', words: 'above' },
  { value: 'eq', label: 'equal', sym: '==', words: 'equal to' },
  { value: 'outside', label: 'outside', sym: 'outside', words: 'outside' },
]
const MORE_OPS: { value: CompareOp; words: string }[] = [
  { value: 'le', words: 'at most' },
  { value: 'ge', words: 'at least' },
  { value: 'ne', words: 'not' },
  { value: 'inside', words: 'inside' },
]

function plural(n: number, word: string) {
  return `${count.format(n)} ${word}${n === 1 ? '' : 's'}`
}

function unitText(v: number, unit?: string | null) {
  const n = count.format(v)
  if (!unit) return n
  return unit === '%' ? `${n}%` : `${n} ${unit}`
}

function opWords(op: CompareOp) {
  return OPS.find((o) => o.value === op)?.words ?? MORE_OPS.find((o) => o.value === op)?.words ?? op
}

/** For a geofence rule: "Leaves", "Inside for 2 h". */
function sideText(c: RuleDefinition['condition']) {
  const inside = c.value !== 0
  if (!c.for_secs) return inside ? 'Arrives' : 'Leaves'
  return `${inside ? 'Inside' : 'Outside'} for ${secs(c.for_secs)}`
}

/** "arrives in North depot", "stays outside North depot for 2 h", for the rule's sentence. */
function geofenceVerb(c: RuleDefinition['condition'], title: string) {
  const inside = c.value !== 0
  if (!c.for_secs) return inside ? `arrives in ${title}` : `leaves ${title}`
  return `stays ${inside ? 'inside' : 'outside'} ${title} for ${secs(c.for_secs)}`
}

/** "Below 60 W for 10 min". */
function conditionText(def: RuleDefinition, unit?: string | null) {
  const c = def.condition
  if (def.trigger.geofence) return sideText(c)
  const what =
    c.op === 'outside' || c.op === 'inside'
      ? `${opWords(c.op)} ${count.format(c.value)}–${unitText(c.value2 ?? c.value, unit)}`
      : `${opWords(c.op)} ${unitText(c.value, unit)}`
  const sentence = what.charAt(0).toUpperCase() + what.slice(1)
  return c.for_secs > 0 ? `${sentence} for ${secs(c.for_secs)}` : sentence
}

function actionTitle(a: RuleAction) {
  if (a.type === 'open_alert') return 'Open alert'
  if (a.type === 'notify') {
    const ch = a.channel === 'sms' ? 'SMS' : a.channel === 'whatsapp' ? 'WhatsApp' : a.channel === 'email' ? 'email' : 'push'
    return `Notify ${a.to} on ${ch}`
  }
  return 'Call webhooks'
}

function ActionIcon({ a, className }: { a: RuleAction; className?: string }) {
  const Icon = a.type === 'open_alert' ? BellIcon : a.type === 'notify' ? MessageCircleIcon : WebhookIcon
  return <Icon className={className} aria-hidden="true" />
}

function useGeofences(slug: string) {
  return useQuery({ queryKey: ['projects', slug, 'geofences'], queryFn: () => api.geofences(slug) })
}

function fenceTitle(fences: Geofence[] | undefined, name: string) {
  return fences?.find((f) => f.name === name)?.title ?? name
}

function useCatalog(slug: string) {
  return useQuery({ queryKey: catalogKey(slug), queryFn: () => api.telemetryCatalog(slug) })
}

function fieldOf(catalog: TelemetryCatalog | undefined, name: string) {
  return catalog?.fields.find((f) => f.name === name)
}

function typeName(catalog: TelemetryCatalog | undefined, slug?: string) {
  if (!slug) return 'any device'
  return catalog?.types.find((t) => t.slug === slug)?.name ?? slug
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <Button
      variant="ghost"
      size="icon"
      aria-label={copied ? 'Copied' : `Copy ${label}`}
      title={copied ? 'Copied' : 'Copy'}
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
      {copied ? <CheckIcon className="size-3.5" aria-hidden="true" /> : <CopyIcon className="size-3.5" aria-hidden="true" />}
    </Button>
  )
}

// --- a new rule ---------------------------------------------------------------------------------

function template(name: string, field: string, type: string, geofence = '') {
  if (geofence) {
    return `name     = "${name}"
severity = "warning"

[trigger]
geofence    = "${geofence}"
${type ? `device_type = "${type}"\n` : ''}
# "inside" or "outside"; with \`for\`, only once a device has stayed that long.
[condition]
when = "outside"
for  = "0s"

[group]
by          = "device_id"
clear_after = "0s"

[[action]]
type  = "open_alert"
title = "{device} left ${geofence}"
`
  }
  return `name     = "${name}"
severity = "warning"

[trigger]
telemetry   = "${field}"
${type ? `device_type = "${type}"\n` : ''}
[condition]
when = "${field} > 0"
for  = "10m"

[group]
by          = "device_id"
clear_after = "15m"

[[action]]
type  = "open_alert"
title = "{device}: ${field} at {value}"
`
}

/** Check a rule file as it's typed; the latest answer for what's in the box. */
function useLiveCheck(slug: string, source: string, ready: boolean) {
  const [result, setResult] = useState<{ source: string; check: RuleChecked | null; problem: string | null } | null>(
    null,
  )
  useEffect(() => {
    if (!ready) return
    let live = true
    const t = setTimeout(() => {
      api
        .checkRule(slug, { source })
        .then((c) => live && setResult({ source, check: c, problem: null }))
        .catch((e) => live && setResult({ source, check: null, problem: errorMessage(e) }))
    }, 400)
    return () => {
      live = false
      clearTimeout(t)
    }
  }, [slug, source, ready])
  return result?.source === source ? result : null
}

function NewRuleDialog({ field, type, geofence, onClose }: { field: string; type: string; geofence: string; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [source, setSource] = useState(() => template('new-rule', field || 'temp_c', type, geofence))
  const nameOk = /^[a-z0-9][a-z0-9-]{0,38}$/.test(name)
  const live = useLiveCheck(slug, source, nameOk)
  const problem = !nameOk ? (name ? 'Names are a-z, 0-9 and -, like lamp-under-power.' : null) : (live?.problem ?? null)
  const check = nameOk ? (live?.check ?? null) : null

  const create = useMutation({
    mutationFn: () => api.putRule(slug, name, { source }),
    onSuccess: async (d) => {
      await qc.invalidateQueries({ queryKey: rulesKey(slug) })
      qc.setQueryData(ruleKey(slug, d.definition.name), d)
      onClose()
      navigate(paths.rule(slug, d.definition.name))
    },
    meta: { success: (d) => `Created ${(d as RuleDetail).definition.name}` },
  })

  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[720px]">
        <DialogHeader>
          <DialogTitle>New rule</DialogTitle>
          <DialogDescription>
            {geofence
              ? 'A geofence rule acts for each device that arrives in or leaves the geofence, or stays on one side long enough. You can change it in the flow afterwards.'
              : 'A rule watches one telemetry field as it arrives and acts for each device where its condition holds long enough. You can change it in the flow afterwards.'}
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={(e) => {
            e.preventDefault()
            if (check) create.mutate()
          }}
        >
          <Field label="Name" htmlFor="rule-name" hint="rules/<name>.toml; also names its alerts.">
            <Input
              id="rule-name"
              value={name}
              maxLength={39}
              placeholder="lamp-under-power"
              onChange={(e) => {
                const n = e.target.value.toLowerCase()
                setName(n)
                setSource((s) => s.replace(/^name(\s*)=\s*".*"$/m, `name$1= "${n}"`))
              }}
            />
          </Field>
          <Field label={`rules/${name || '…'}.toml`} htmlFor="rule-source">
            <Textarea
              id="rule-source"
              value={source}
              spellCheck={false}
              rows={18}
              onChange={(e) => setSource(e.target.value)}
              className="font-mono text-[13px] leading-[1.55]"
            />
          </Field>
          {problem ? (
            <Alert tone="danger">{problem}</Alert>
          ) : check ? (
            <p className="m-0 text-[14px] text-muted-foreground">
              Watches {plural(check.devices, 'device')} now. {conditionText(check.definition)}, then{' '}
              {check.definition.actions.length === 0
                ? 'nothing yet: add an action.'
                : check.definition.actions.map(actionTitle).join(', ').toLowerCase() + '.'}
            </p>
          ) : null}
          {create.error ? <Alert tone="danger">{errorMessage(create.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={!check || create.isPending}>
              {create.isPending ? 'Creating…' : 'Create rule'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

// --- the list -----------------------------------------------------------------------------------

function RuleList() {
  const slug = useProjectSlug() ?? ''
  const [params, setParams] = useSearchParams()
  const q = useQuery({ queryKey: rulesKey(slug), queryFn: () => api.rules(slug) })
  const fences = useGeofences(slug)
  const [adding, setAdding] = useState(false)
  const fromLink = params.get('new') === '1'
  const open = adding || fromLink
  const close = () => {
    setAdding(false)
    if (fromLink) setParams({}, { replace: true })
  }

  const navigate = useNavigate()
  const list = q.data ?? []
  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title="Rules"
          description="Rules watch device telemetry and geofences as readings arrive. When one holds, Floor opens an alert, tells someone, or calls your webhooks."
          actions={
            <Button onClick={() => setAdding(true)}>
              <PlusIcon className="size-4" aria-hidden="true" />
              New rule
            </Button>
          }
        />
        {q.error ? <Alert tone="danger">{errorMessage(q.error)}</Alert> : null}
        <Card aria-labelledby="rules-all" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3.5">
            <h2 id="rules-all" className="m-0 text-[15px] font-medium text-heading">
              Device rules
            </h2>
            {q.data ? (
              <span className="text-[13.5px] text-muted-foreground">
                {plural(list.length, 'rule')}
                {list.some((r) => r.firing > 0) ? ` · ${plural(list.reduce((n, r) => n + r.firing, 0), 'device')} firing` : ''}
              </span>
            ) : null}
          </div>
          {!q.data ? (
            <div className="m-5 h-16 animate-pulse rounded-md bg-muted" />
          ) : list.length === 0 ? (
            <div className="flex flex-col items-start gap-1.5 px-5 py-4">
              <p className="m-0 text-heading">No rules yet.</p>
              <p className="m-0 max-w-[560px] text-[14px] text-muted-foreground">
                Start from a field in Telemetry (Make a rule), or write one here. Each rule is a small TOML file, the same one the flow draws.
              </p>
            </div>
          ) : (
            <Table stackBelow={720} className="text-[14px]">
              <TableHeader>
                <TableRow>
                  <TableHead className="pl-5">Rule</TableHead>
                  <TableHead>Watches</TableHead>
                  <TableHead>Now</TableHead>
                  <TableHead className="text-right">Fired in 30 d</TableHead>
                  <TableHead className="pr-5 text-right">Changed</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {list.map((r) => (
                  <TableRow key={r.name} className="cursor-pointer" onClick={() => navigate(paths.rule(slug, r.name))}>
                    <TableCell className="pl-5">
                      <Link to={paths.rule(slug, r.name)} className="font-mono font-medium text-heading no-underline" onClick={(e) => e.stopPropagation()}>
                        {r.name}
                      </Link>
                      <span className="mt-0.5 block text-[13px] text-muted-foreground">{r.severity === 'critical' ? 'Critical' : 'Warning'}</span>
                    </TableCell>
                    <TableCell>
                      <span className="font-mono text-[13px]">{r.trigger.device_type ?? 'any device'}</span>
                      <span className="text-muted-foreground">
                        {' · '}
                        {r.trigger.geofence ? `geofence ${fenceTitle(fences.data, r.trigger.geofence)}` : <span className="font-mono text-[13px]">{r.trigger.telemetry}</span>}
                      </span>
                      {r.description ? <span className="mt-0.5 block max-w-[420px] text-[13px] text-muted-foreground">{r.description}</span> : null}
                    </TableCell>
                    <TableCell>
                      {!r.enabled ? (
                        <Badge tone="neutral">Off</Badge>
                      ) : r.firing > 0 ? (
                        <Badge tone={r.severity === 'critical' ? 'danger' : 'warning'}>{r.firing} firing</Badge>
                      ) : (
                        <span className="text-muted-foreground">Quiet</span>
                      )}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{count.format(r.fired_30d)}</TableCell>
                    <TableCell className="pr-5 text-right whitespace-nowrap text-muted-foreground" title={`v${r.version} · ${r.updated_by}`}>
                      {formatWhen(r.updated_at)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
      </div>

      <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
        <section className="flex flex-col gap-2">
          <h2 className="m-0 text-[12px] font-medium text-faint">Geofences</h2>
          {fences.data?.length ? (
            <dl className="m-0">
              {fences.data.slice(0, 8).map((f) => (
                <div key={f.name} className="flex min-h-8 items-baseline gap-3 py-1">
                  <dt className="w-[120px] shrink-0 truncate text-muted-foreground">{f.title}</dt>
                  <dd className="m-0 text-foreground">{plural(f.inside, 'device')}</dd>
                </div>
              ))}
            </dl>
          ) : (
            <p className="m-0 text-muted-foreground">No geofences yet. Draw one on the map, then a rule can watch devices leave or enter it.</p>
          )}
          <div>
            <Button size="sm" variant="secondary" asChild>
              <Link to={paths.map(slug)} className="no-underline">
                <MapIcon aria-hidden="true" />
                Draw on the map
              </Link>
            </Button>
          </div>
        </section>
        <section className="flex flex-col gap-2">
          <h2 className="m-0 text-[12px] font-medium text-faint">How rules run</h2>
          <p className="m-0 text-muted-foreground">
            Floor checks each reading as it arrives and picks up a changed rule within 30 s. One alert per device, cleared once the condition stops for the time you set.
          </p>
        </section>
      </aside>
      {open ? <NewRuleDialog field={params.get('field') ?? ''} type={params.get('type') ?? ''} geofence={params.get('geofence') ?? ''} onClose={close} /> : null}
    </div>
  )
}

// --- the flow -----------------------------------------------------------------------------------

type NodeId = 'trigger' | 'condition' | 'group' | `action-${number}`

function FlowNode({
  kind,
  icon,
  title,
  lines,
  selected,
  onSelect,
  tone,
}: {
  kind: string
  icon: React.ReactNode
  title: React.ReactNode
  lines: React.ReactNode[]
  selected: boolean
  onSelect: () => void
  tone?: 'danger'
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-pressed={selected}
      className={cn(
        'flex w-full cursor-pointer flex-col gap-1 rounded-xl border bg-card px-3.5 py-2.5 text-left shadow-[0_1px_2px_rgba(30,38,33,0.05)] transition-colors hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)]',
        selected ? 'border-brand ring-2 ring-brand/20' : 'border-border',
      )}
    >
      <span className="flex items-center gap-1.5 text-[12.5px] text-muted-foreground">
        <span className={cn('flex size-5 items-center justify-center rounded-md bg-muted', tone === 'danger' && 'bg-destructive-bg text-destructive')}>
          {icon}
        </span>
        {kind}
        {selected ? ' · selected' : ''}
      </span>
      <span className="font-medium text-heading">{title}</span>
      {lines.map((l, i) => (
        <span key={i} className="text-[13px] text-muted-foreground">
          {l}
        </span>
      ))}
    </button>
  )
}

function Edge({ label }: { label?: string }) {
  return (
    <div className="flex h-9 items-center justify-center gap-2" aria-hidden="true">
      <span className="h-full w-px bg-faint" />
      {label ? <span className="text-[12px] text-muted-foreground">{label}</span> : null}
    </div>
  )
}

function Flow({
  def,
  d,
  catalog,
  fences,
  selected,
  onSelect,
}: {
  def: RuleDefinition
  d: RuleDetail
  catalog?: TelemetryCatalog
  fences?: Geofence[]
  selected: NodeId
  onSelect: (n: NodeId) => void
}) {
  const field = fieldOf(catalog, def.trigger.telemetry)
  const n = def.actions.length
  return (
    <div
      className="flex flex-col items-stretch rounded-xl border border-border bg-inner bg-[radial-gradient(#DCE1DD_1px,transparent_1px)] p-4 [background-size:16px_16px] sm:p-6"
      aria-label="Rule flow"
    >
      <div className="mx-auto flex w-full max-w-[300px] flex-col">
        <FlowNode
          kind="Trigger"
          icon={<ZapIcon className="size-3.5" />}
          title={
            def.trigger.geofence ? (
              <>A device crosses {fenceTitle(fences, def.trigger.geofence)}</>
            ) : (
              <>
                Telemetry <span className="font-mono">{def.trigger.telemetry}</span> arrives
              </>
            )
          }
          lines={[
            def.trigger.geofence
              ? `Watching ${def.trigger.device_type ? typeName(catalog, def.trigger.device_type) : 'every type'} · ${plural(d.devices, 'device')}`
              : `From ${typeName(catalog, def.trigger.device_type)} · ${plural(d.devices, 'device')}`,
          ]}
          selected={selected === 'trigger'}
          onSelect={() => onSelect('trigger')}
        />
        <Edge
          label={
            def.trigger.geofence
              ? `${compact.format(d.readings_24h)} crossings in 24 h`
              : `${compact.format(d.readings_24h)} readings in 24 h`
          }
        />
        <FlowNode
          kind="Condition"
          icon={<DiamondIcon className="size-3.5" />}
          title={conditionText(def, field?.unit)}
          lines={def.condition.only_if ? [<>Only while <span className="font-mono">{def.condition.only_if.replace(/^!/, '')}</span> is {def.condition.only_if.startsWith('!') ? 'false' : 'true'}</>] : []}
          selected={selected === 'condition'}
          onSelect={() => onSelect('condition')}
        />
        <Edge label={`true for ${plural(d.firing.length, 'device')} now`} />
        <FlowNode
          kind="Group"
          icon={<LayersIcon className="size-3.5" />}
          title="One alert per device"
          lines={[`Clears after ${secs(def.group.clear_after_secs)} back`]}
          selected={selected === 'group'}
          onSelect={() => onSelect('group')}
        />
      </div>
      {n > 0 ? (
        <>
          <Edge />
          <div className="relative">
            {n > 1 ? (
              <span
                aria-hidden="true"
                className="absolute top-0 hidden h-px bg-faint sm:block"
                style={{ left: `${50 / n}%`, right: `${50 / n}%` }}
              />
            ) : null}
            <div className={cn('grid gap-3', n === 1 ? 'mx-auto w-full max-w-[300px]' : n === 2 ? 'sm:grid-cols-2' : 'sm:grid-cols-3')}>
              {def.actions.map((a, i) => (
                <div key={i} className="flex flex-col">
                  <span className="mx-auto hidden h-4 w-px bg-faint sm:block" aria-hidden="true" />
                  <FlowNode
                    kind="Action"
                    icon={<ActionIcon a={a} className="size-3.5" />}
                    tone={a.type === 'open_alert' ? 'danger' : undefined}
                    title={actionTitle(a)}
                    lines={
                      a.type === 'open_alert'
                        ? [
                            <Badge key="s" tone={(a.severity ?? def.severity) === 'critical' ? 'danger' : 'warning'}>
                              {a.severity ?? def.severity}
                            </Badge>,
                            a.title ? `“${a.title}”` : 'Titled with the device and value',
                          ]
                        : a.type === 'notify'
                          ? [a.template ? `Template ${a.template}` : 'The alert title as text']
                          : [`Sends ${a.event} to the project's webhooks`]
                    }
                    selected={selected === `action-${i}`}
                    onSelect={() => onSelect(`action-${i}`)}
                  />
                </div>
              ))}
            </div>
          </div>
        </>
      ) : null}
    </div>
  )
}

// --- the node editor ----------------------------------------------------------------------------

function NumberInput({
  id,
  value,
  onChange,
  suffix,
  min,
}: {
  id: string
  value: number
  onChange: (v: number) => void
  suffix?: string | null
  min?: number
}) {
  const [text, setText] = useState(String(value))
  const [was, setWas] = useState(value)
  if (value !== was) {
    setWas(value)
    setText(String(value))
  }
  return (
    <div className="relative">
      <Input
        id={id}
        inputMode="decimal"
        value={text}
        onChange={(e) => {
          setText(e.target.value)
          const v = Number(e.target.value)
          if (e.target.value.trim() !== '' && Number.isFinite(v) && (min == null || v >= min)) {
            setWas(v)
            onChange(v)
          }
        }}
        className={suffix ? 'pr-12' : undefined}
      />
      {suffix ? (
        <span className="pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[13px] text-muted-foreground">
          {suffix}
        </span>
      ) : null}
    </div>
  )
}

const GAPS = [
  { value: '', label: 'Never start over on gaps' },
  { value: '120', label: 'Start over after gaps over 2 min' },
  { value: '300', label: 'Start over after gaps over 5 min' },
  { value: '900', label: 'Start over after gaps over 15 min' },
  { value: '3600', label: 'Start over after gaps over 1 h' },
]

function NodeEditor({
  def,
  d,
  catalog,
  fences,
  node,
  change,
  onRemove,
}: {
  def: RuleDefinition
  d: RuleDetail
  catalog?: TelemetryCatalog
  fences?: Geofence[]
  node: NodeId
  change: (f: (r: RuleDefinition) => RuleDefinition) => void
  onRemove: (i: number) => void
}) {
  const field = fieldOf(catalog, def.trigger.telemetry)
  const typeFields = (catalog?.fields ?? []).filter(
    (f) => !def.trigger.device_type || f.types.includes(def.trigger.device_type),
  )
  const c = def.condition

  const slug = useProjectSlug() ?? ''
  const geofence = def.trigger.geofence
  const kindSwitch = (
    <ToggleGroup
      type="single"
      variant="segment"
      aria-label="Starts when"
      value={geofence != null ? 'geofence' : 'telemetry'}
      onValueChange={(v) => {
        if (!v) return
        change((r) =>
          v === 'geofence'
            ? {
                ...r,
                trigger: { telemetry: '', geofence: fences?.[0]?.name ?? '', device_type: r.trigger.device_type },
                condition: { op: 'eq', value: 0, for_secs: 0 },
                group: { ...r.group, clear_after_secs: 0 },
              }
            : {
                ...r,
                trigger: { telemetry: catalog?.fields[0]?.name ?? 'temp_c', device_type: r.trigger.device_type },
                condition: { op: 'gt', value: 0, for_secs: 600 },
              },
        )
      }}
    >
      <ToggleGroupItem value="telemetry">Telemetry arrives</ToggleGroupItem>
      <ToggleGroupItem value="geofence">A geofence is crossed</ToggleGroupItem>
    </ToggleGroup>
  )

  if (node === 'trigger' && geofence != null) {
    const fence = fences?.find((f) => f.name === geofence)
    return (
      <div className="flex flex-col gap-4">
        {kindSwitch}
        <Field label="Geofence" htmlFor="n-fence">
          <Select
            id="n-fence"
            value={geofence}
            placeholder="Pick a geofence"
            onValueChange={(v) => change((r) => ({ ...r, trigger: { ...r.trigger, geofence: v } }))}
            options={(fences ?? []).map((f) => ({ value: f.name, label: f.title }))}
          />
        </Field>
        <Field label="Watching devices of type" htmlFor="n-type">
          <Select
            id="n-type"
            value={def.trigger.device_type ?? ''}
            onValueChange={(v) => change((r) => ({ ...r, trigger: { ...r.trigger, device_type: v || undefined } }))}
            options={[{ value: '', label: 'Every type the geofence watches' }, ...(catalog?.types ?? []).map((t) => ({ value: t.slug, label: t.name }))]}
          />
        </Field>
        <p className="m-0 text-[14px] text-muted-foreground">
          {fence ? `${plural(fence.inside, 'device')} inside now; ${plural(fence.crossings_today, 'crossing')} today. ` : ''}
          {fences && !fences.length ? 'This project has no geofences yet. ' : ''}
          <Link to={paths.map(slug)}>{fences?.length ? 'See them on the map' : 'Draw one on the map'}</Link>
        </p>
      </div>
    )
  }

  if (node === 'condition' && geofence != null) {
    const inside = c.value !== 0
    return (
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <span className="text-[14px] font-medium text-heading">When a device</span>
          <ToggleGroup
            type="single"
            variant="segment"
            aria-label="When a device"
            value={inside ? 'inside' : 'outside'}
            onValueChange={(v) => {
              if (v) change((r) => ({ ...r, condition: { ...r.condition, op: 'eq', value: v === 'inside' ? 1 : 0 } }))
            }}
          >
            <ToggleGroupItem value="inside">{c.for_secs ? 'Stays inside' : 'Arrives'}</ToggleGroupItem>
            <ToggleGroupItem value="outside">{c.for_secs ? 'Stays outside' : 'Leaves'}</ToggleGroupItem>
          </ToggleGroup>
        </div>
        <Field
          label="Only once it has stayed"
          htmlFor="n-stay"
          hint={c.for_secs ? `Fires once a device has been ${inside ? 'inside' : 'outside'} for ${secs(c.for_secs)}.` : 'Zero fires as it crosses.'}
        >
          <NumberInput
            id="n-stay"
            value={Math.round(c.for_secs / 60)}
            suffix="min"
            min={0}
            onChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, for_secs: Math.round(v * 60) } }))}
          />
        </Field>
        <p className="m-0 text-[13px] text-muted-foreground">
          A crossing counts once the device has been on the new side for the geofence’s own wait, so one jumpy position doesn’t fire.
        </p>
      </div>
    )
  }

  if (node === 'trigger') {
    const types = catalog?.types.filter((t) => field?.types.includes(t.slug) ?? true) ?? []
    return (
      <div className="flex flex-col gap-4">
        {kindSwitch}
        <Field label="Telemetry" htmlFor="n-field">
          <Select
            id="n-field"
            value={def.trigger.telemetry}
            onValueChange={(v) => change((r) => ({ ...r, trigger: { ...r.trigger, telemetry: v } }))}
            options={(catalog?.fields ?? [{ name: def.trigger.telemetry, unit: null, type: 'float', types: [] }]).map((f) => ({
              value: f.name,
              label: (
                <span>
                  <span className="font-mono">{f.name}</span>
                  {f.unit ? <span className="text-muted-foreground"> · {f.unit}</span> : null}
                </span>
              ),
            }))}
          />
        </Field>
        <Field label="From devices of type" htmlFor="n-type">
          <Select
            id="n-type"
            value={def.trigger.device_type ?? ''}
            onValueChange={(v) => change((r) => ({ ...r, trigger: { ...r.trigger, device_type: v || undefined } }))}
            options={[{ value: '', label: 'Any type that reports it' }, ...types.map((t) => ({ value: t.slug, label: t.name }))]}
          />
        </Field>
        <p className="m-0 text-[14px] text-muted-foreground">
          {plural(d.devices, 'device')} send {def.trigger.telemetry}; {compact.format(d.readings_24h)} readings in the last
          24 h.
        </p>
      </div>
    )
  }

  if (node === 'condition') {
    const op = OPS.some((o) => o.value === c.op) ? c.op : 'lt'
    const bools = typeFields.filter((f) => f.type === 'bool')
    const onlyKey = c.only_if?.replace(/^!/, '') ?? ''
    return (
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <span className="text-[14px] font-medium text-heading">Is</span>
          <ToggleGroup
            type="single"
            variant="segment"
            aria-label="Comparison"
            value={op}
            onValueChange={(v) => {
              if (!v) return
              const o = v as CompareOp
              change((r) => ({
                ...r,
                condition: {
                  ...r.condition,
                  op: o,
                  value2: o === 'outside' || o === 'inside' ? (r.condition.value2 ?? r.condition.value + 10) : undefined,
                },
              }))
            }}
          >
            {OPS.map((o) => (
              <ToggleGroupItem key={o.value} value={o.value}>
                {o.label}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label={op === 'outside' ? 'From' : 'Value'} htmlFor="n-value">
            <NumberInput
              id="n-value"
              value={c.value}
              suffix={field?.unit}
              onChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, value: v } }))}
            />
          </Field>
          {op === 'outside' ? (
            <Field label="To" htmlFor="n-value2">
              <NumberInput
                id="n-value2"
                value={c.value2 ?? c.value}
                suffix={field?.unit}
                onChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, value2: v } }))}
              />
            </Field>
          ) : (
            <Field label="For at least" htmlFor="n-for">
              <NumberInput
                id="n-for"
                value={Math.round(c.for_secs / 60)}
                suffix="min"
                min={0}
                onChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, for_secs: Math.round(v * 60) } }))}
              />
            </Field>
          )}
        </div>
        {op === 'outside' ? (
          <Field label="For at least" htmlFor="n-for2">
            <NumberInput
              id="n-for2"
              value={Math.round(c.for_secs / 60)}
              suffix="min"
              min={0}
              onChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, for_secs: Math.round(v * 60) } }))}
            />
          </Field>
        ) : null}
        {bools.length > 0 || c.only_if ? (
          <div className="flex flex-col gap-2 rounded-xl bg-muted px-3 py-2.5">
            <label className="flex items-center justify-between gap-3 text-[14px] text-heading">
              <span>
                Only while{' '}
                {onlyKey ? <span className="font-mono">{onlyKey}</span> : 'a switch'} is{' '}
                {c.only_if?.startsWith('!') ? 'false' : 'true'}
              </span>
              <Switch
                checked={!!c.only_if}
                onCheckedChange={(on) =>
                  change((r) => ({ ...r, condition: { ...r.condition, only_if: on ? (bools[0]?.name ?? onlyKey) || undefined : undefined } }))
                }
                aria-label="Only while"
              />
            </label>
            {c.only_if && bools.length > 1 ? (
              <Select
                aria-label="Switch field"
                value={onlyKey}
                onValueChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, only_if: v } }))}
                options={bools.map((f) => ({ value: f.name, label: <span className="font-mono">{f.name}</span> }))}
              />
            ) : null}
          </div>
        ) : null}
        <Field label="When readings are missing" htmlFor="n-gaps">
          <Select
            id="n-gaps"
            value={c.gap_secs == null ? '' : String(c.gap_secs)}
            onValueChange={(v) => change((r) => ({ ...r, condition: { ...r.condition, gap_secs: v ? Number(v) : undefined } }))}
            options={
              c.gap_secs == null || GAPS.some((g) => g.value === String(c.gap_secs))
                ? GAPS
                : [...GAPS, { value: String(c.gap_secs), label: `Start over after gaps over ${secs(c.gap_secs)}` }]
            }
          />
        </Field>
        <p className="m-0 text-[14px] text-muted-foreground">
          {d.firing.length === 0
            ? 'Not holding for any device now.'
            : `Holding now for ${d.firing
                .slice(0, 3)
                .map((f) => `${f.device} since ${formatTime(f.since)}`)
                .join(', ')}${d.firing.length > 3 ? ` and ${d.firing.length - 3} more` : ''}.`}
        </p>
      </div>
    )
  }

  if (node === 'group') {
    return (
      <div className="flex flex-col gap-4">
        <p className="m-0 text-[14px] text-muted-foreground">
          Each device fires on its own, with one open alert at a time.
        </p>
        <Field label="Clears after this long back" htmlFor="n-clear">
          <NumberInput
            id="n-clear"
            value={Math.round(def.group.clear_after_secs / 60)}
            suffix="min"
            min={0}
            onChange={(v) => change((r) => ({ ...r, group: { clear_after_secs: Math.round(v * 60) } }))}
          />
        </Field>
      </div>
    )
  }

  const i = Number(node.slice('action-'.length))
  const a = def.actions[i]
  if (!a) return null
  const setAction = (next: RuleAction) =>
    change((r) => ({ ...r, actions: r.actions.map((x, j) => (j === i ? next : x)) }))
  return (
    <div className="flex flex-col gap-4">
      {a.type === 'open_alert' ? (
        <>
          <Field label="Severity" htmlFor="n-sev">
            <Select
              id="n-sev"
              value={a.severity ?? ''}
              onValueChange={(v) => setAction({ ...a, severity: (v || undefined) as AlertSeverity | undefined })}
              options={[
                { value: '', label: `The rule's (${def.severity})` },
                { value: 'critical', label: 'Critical' },
                { value: 'warning', label: 'Warning' },
              ]}
            />
          </Field>
          <Field
            label="Title"
            htmlFor="n-title"
            hint={
              <>
                <span className="font-mono">{'{device}'}</span>, <span className="font-mono">{'{value}'}</span>, any field
                like <span className="font-mono">{`{${def.trigger.telemetry}}`}</span> or label like{' '}
                <span className="font-mono">{'{site}'}</span>.
              </>
            }
          >
            <Input id="n-title" value={a.title} maxLength={200} onChange={(e) => setAction({ ...a, title: e.target.value })} />
          </Field>
        </>
      ) : a.type === 'notify' ? (
        <>
          <Field label="Channel" htmlFor="n-ch">
            <Select
              id="n-ch"
              value={a.channel}
              onValueChange={(v) => setAction({ ...a, channel: v as typeof a.channel })}
              options={[
                { value: 'email', label: 'Email' },
                { value: 'sms', label: 'SMS' },
                { value: 'whatsapp', label: 'WhatsApp' },
                { value: 'push', label: 'Push' },
              ]}
            />
          </Field>
          <Field label="To" htmlFor="n-to" hint="A number, an address or a user, as in Messaging.">
            <Input id="n-to" value={a.to} maxLength={200} onChange={(e) => setAction({ ...a, to: e.target.value })} />
          </Field>
          <Field label="Template" htmlFor="n-tpl" hint="Empty sends the alert title as text (email and push).">
            <Input
              id="n-tpl"
              value={a.template ?? ''}
              onChange={(e) => setAction({ ...a, template: e.target.value || undefined })}
            />
          </Field>
        </>
      ) : (
        <Field label="Event" htmlFor="n-ev" hint="Sent to the project's webhook endpoints, signed; rule.cleared follows when it clears.">
          <Input id="n-ev" value={a.event} maxLength={64} onChange={(e) => setAction({ ...a, event: e.target.value })} />
        </Field>
      )}
      <div>
        <Button variant="secondary" size="sm" className="text-destructive" onClick={() => onRemove(i)}>
          Remove node
        </Button>
      </div>
    </div>
  )
}

// --- test, firing, file, history ------------------------------------------------------------------

function TestCard({ def, name }: { def: RuleDefinition; name: string }) {
  const slug = useProjectSlug() ?? ''
  const [hours, setHours] = useState<24 | 168>(24)
  const [tested, setTested] = useState(def)
  const body = JSON.stringify(tested)
  const q = useQuery({
    queryKey: ['projects', slug, 'rules', name, 'test', hours, body],
    queryFn: () => api.testRule(slug, { definition: tested, hours }),
    staleTime: 60_000,
  })
  const stale = JSON.stringify(def) !== body
  const r = q.data
  const max = r ? Math.max(1, ...r.timeline.map((t) => t[1])) : 1
  const fired = r?.fires.length ?? 0
  const devices = r ? [...new Set(r.fires.map((f) => f.device))] : []
  const span = hours === 24 ? '24 h' : '7 days'
  return (
    <Card aria-labelledby="rule-test" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3">
        <h2 id="rule-test" className="m-0 text-[15px] font-medium text-heading">
          Test against real readings
        </h2>
        <span className="flex items-center gap-2">
          <ToggleGroup
            type="single"
            variant="segment"
            aria-label="Replay"
            size="sm"
            value={String(hours)}
            onValueChange={(v) => {
              if (v) setHours(Number(v) as 24 | 168)
            }}
          >
            <ToggleGroupItem value="24">24 h</ToggleGroupItem>
            <ToggleGroupItem value="168">7 days</ToggleGroupItem>
          </ToggleGroup>
          {stale ? (
            <Button size="sm" variant="secondary" onClick={() => setTested(def)}>
              Replay changes
            </Button>
          ) : null}
        </span>
      </div>
      <div className="flex flex-col gap-3 px-5 py-4">
        {q.error ? (
          <Alert tone="danger">{errorMessage(q.error)}</Alert>
        ) : !r ? (
          <p className="m-0 text-muted-foreground">Replaying the last {span}…</p>
        ) : (
          <>
            <p className="m-0 text-heading">
              Replayed on the last {span}
              {stale ? ' (as saved)' : ''}: would have fired{' '}
              {fired === 0 ? 'never' : fired === 1 ? 'once' : `${count.format(fired)} times`}
              {devices.length ? ` (${devices.slice(0, 3).join(', ')}${devices.length > 3 ? ` and ${devices.length - 3} more` : ''})` : ''}.
            </p>
            <div className="flex h-7 items-end gap-px rounded-md bg-muted px-1 py-1" role="img" aria-label={`Devices firing over the last ${span}`}>
              {r.timeline.map(([t, n]) => (
                <span
                  key={t}
                  className={cn('flex-1 rounded-[2px]', n > 0 ? 'bg-destructive' : 'bg-transparent')}
                  style={{ height: n > 0 ? `${30 + (70 * n) / max}%` : '100%', opacity: n > 0 ? 1 : undefined }}
                  title={n > 0 ? `${n} firing` : undefined}
                />
              ))}
            </div>
            <div className="flex justify-between text-[12px] text-muted-foreground">
              <span>{hours === 24 ? '24 h ago' : '7 days ago'}</span>
              <span>{hours === 24 ? '12 h ago' : '3½ days ago'}</span>
              <span>now</span>
            </div>
            <p className="m-0 text-[13px] text-muted-foreground">
              {plural(r.devices, 'device')} · {compact.format(r.readings)} readings · took{' '}
              {r.took_ms < 1000 ? `${r.took_ms} ms` : `${(r.took_ms / 1000).toFixed(1)} s`}
              {r.truncated ? ' · cut to the latest 2 M readings' : ''}
            </p>
          </>
        )}
      </div>
    </Card>
  )
}

function labelsText(f: RuleFiring) {
  return Object.values(f.labels)
    .filter((v) => typeof v === 'string')
    .slice(0, 2)
    .join(' · ')
}

function FiringCard({ d }: { d: RuleDetail }) {
  const slug = useProjectSlug() ?? ''
  return (
    <Card aria-labelledby="rule-firing" className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3">
        <span className="flex items-baseline gap-2">
          <h2 id="rule-firing" className="m-0 text-[15px] font-medium text-heading">
            Firing now
          </h2>
          <span className="text-[13px] text-muted-foreground">{plural(d.firing.length, 'device')}</span>
        </span>
        <Link to={paths.alerts(slug)} className="text-[13.5px] text-muted-foreground no-underline hover:text-ink">
          Open in Alerts
        </Link>
      </div>
      {d.firing.length === 0 ? (
        <p className="m-0 px-5 py-4 text-[14px] text-subtle">Not firing for any device.</p>
      ) : (
        <Table stackBelow={640} className="text-[14px]">
          <TableHeader>
            <TableRow>
              <TableHead className="pl-5">Device</TableHead>
              <TableHead>Where</TableHead>
              <TableHead className="text-right">Value</TableHead>
              <TableHead>Since</TableHead>
              <TableHead className="pr-5">Done</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {d.firing.slice(0, 8).map((f) => (
              <TableRow key={f.device}>
                <TableCell className="pl-5">
                  <Link to={paths.device(slug, f.device)} className="font-mono text-heading no-underline hover:underline">
                    {f.device}
                  </Link>
                  <div className="text-[13px] text-muted-foreground">{f.title}</div>
                </TableCell>
                <TableCell className="text-muted-foreground">{labelsText(f) || '—'}</TableCell>
                <TableCell className="text-right tabular-nums">{f.value == null ? '—' : compact.format(f.value)}</TableCell>
                <TableCell className="whitespace-nowrap text-muted-foreground">{formatTime(f.since)}</TableCell>
                <TableCell className="pr-5 text-muted-foreground">{f.actions.length ? f.actions.join(' · ') : '—'}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-muted-foreground">
        {d.firing.length > 8 ? `And ${d.firing.length - 8} more. ` : ''}Fired {d.fired_30d === 1 ? 'once' : `${count.format(d.fired_30d)} times`} in 30 days.
      </p>
    </Card>
  )
}

function EditFileDialog({ d, onClose }: { d: RuleDetail; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const name = d.definition.name
  const [source, setSource] = useState(d.source)
  const live = useLiveCheck(slug, source, true)
  const save = useMutation({
    mutationFn: () => api.putRule(slug, name, { source }),
    onSuccess: async (r) => {
      qc.setQueryData(ruleKey(slug, name), r)
      await qc.invalidateQueries({ queryKey: rulesKey(slug) })
      onClose()
    },
    meta: { success: (r) => `Saved ${name} as version ${(r as RuleDetail).version}` },
  })
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[720px]">
        <DialogHeader>
          <DialogTitle>Edit rules/{name}.toml</DialogTitle>
          <DialogDescription>The same rule as the flow. Saving makes version {d.version + 1}.</DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={(e) => {
            e.preventDefault()
            if (live?.check) save.mutate()
          }}
        >
          <Textarea
            aria-label={`rules/${name}.toml`}
            value={source}
            spellCheck={false}
            rows={22}
            onChange={(e) => setSource(e.target.value)}
            className="font-mono text-[13px] leading-[1.55]"
          />
          {live?.problem ? <Alert tone="danger">{live.problem}</Alert> : null}
          {save.error ? <Alert tone="danger">{errorMessage(save.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" disabled={!live?.check || source === d.source || save.isPending}>
              {save.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function VersionDialog({ d, version, onClose }: { d: RuleDetail; version: number; onClose: () => void }) {
  const slug = useProjectSlug() ?? ''
  const name = d.definition.name
  const q = useQuery({
    queryKey: ['projects', slug, 'rules', name, 'versions', version],
    queryFn: () => api.ruleVersion(slug, name, version),
  })
  const lines = q.data ? lineDiff(q.data.source, d.source) : []
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-[720px]">
        <DialogHeader>
          <DialogTitle>
            Version {version} → {d.version}
          </DialogTitle>
          <DialogDescription>What changed in rules/{name}.toml since version {version}.</DialogDescription>
        </DialogHeader>
        {q.error ? (
          <Alert tone="danger">{errorMessage(q.error)}</Alert>
        ) : !q.data ? (
          <p className="m-0 text-muted-foreground">Loading…</p>
        ) : (
          <ScrollArea className="rounded-xl border border-border bg-inner [&>[data-slot=scroll-area-viewport]]:max-h-[60vh]">
            <pre className="m-0 p-3 font-mono text-[12.5px] leading-[1.6] [overflow-wrap:anywhere] whitespace-pre-wrap">
              {lines.map((l, i) => (
                <div
                  key={i}
                  className={cn(
                    l.kind === '+' && 'bg-success-bg text-success',
                    l.kind === '-' && 'bg-destructive-bg text-destructive',
                    l.kind === ' ' && 'text-muted-foreground',
                  )}
                >
                  {l.kind} {l.text}
                </div>
              ))}
            </pre>
          </ScrollArea>
        )}
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Close
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// --- a rule -------------------------------------------------------------------------------------

function RuleView({ name }: { name: string }) {
  const slug = useProjectSlug() ?? ''
  const qc = useQueryClient()
  const navigate = useNavigate()
  const confirm = useConfirm()
  const q = useQuery({ queryKey: ruleKey(slug, name), queryFn: () => api.rule(slug, name) })
  const catalog = useCatalog(slug)
  const fences = useGeofences(slug)
  const [draft, setDraft] = useState<RuleDefinition | null>(null)
  const [node, setNode] = useState<NodeId>('condition')
  const [editing, setEditing] = useState(false)
  const [version, setVersion] = useState<number | null>(null)
  useDocumentTitle(name)
  usePaneCrumb(name)

  const save = useMutation({
    mutationFn: (def: RuleDefinition) => api.putRule(slug, name, { definition: def }),
    onSuccess: async (r) => {
      qc.setQueryData(ruleKey(slug, name), r)
      setDraft(null)
      await qc.invalidateQueries({ queryKey: rulesKey(slug) })
    },
    meta: { success: (r) => `Saved ${name} as version ${(r as RuleDetail).version}` },
  })
  const enable = useMutation({
    mutationFn: (on: boolean) => api.enableRule(slug, name, on),
    onSuccess: async (r) => {
      qc.setQueryData(ruleKey(slug, name), r)
      await qc.invalidateQueries({ queryKey: rulesKey(slug) })
    },
    meta: { success: (r) => ((r as RuleDetail).definition.enabled ? `${name} is on` : `${name} is off`) },
  })
  const duplicate = useMutation({
    mutationFn: (d: RuleDetail) => {
      const copy = `${d.definition.name}-copy`.slice(0, 39)
      return api.putRule(slug, copy, { definition: { ...d.definition, name: copy, enabled: false } })
    },
    onSuccess: async (r) => {
      await qc.invalidateQueries({ queryKey: rulesKey(slug) })
      navigate(paths.rule(slug, r.definition.name))
    },
    meta: { success: (r) => `Made ${(r as RuleDetail).definition.name}, switched off` },
  })

  if (q.error) return <Alert tone="danger">{errorMessage(q.error)}</Alert>
  if (!q.data) return <p className="m-0 text-muted-foreground">Loading {name}…</p>
  const d = q.data
  const def = draft ?? d.definition
  const dirty = draft != null && JSON.stringify(draft) !== JSON.stringify(d.definition)
  const change = (f: (r: RuleDefinition) => RuleDefinition) => setDraft(f(def))
  const field = fieldOf(catalog.data, d.definition.trigger.telemetry)
  const nodes = 3 + def.actions.length
  const addAction = (a: RuleAction) => {
    change((r) => ({ ...r, actions: [...r.actions, a] }))
    setNode(`action-${def.actions.length}`)
  }
  const nodeLabel =
    node === 'trigger' ? 'Trigger' : node === 'condition' ? 'Condition' : node === 'group' ? 'Group' : 'Action'
  const nodeIndex =
    node === 'trigger' ? 1 : node === 'condition' ? 2 : node === 'group' ? 3 : 4 + Number(node.slice('action-'.length))
  const sentence =
    d.definition.description ||
    `${d.definition.actions.some((a) => a.type === 'open_alert') ? `Opens a ${d.definition.severity} alert` : 'Acts'} when ${
      d.definition.trigger.geofence
        ? `${d.definition.trigger.device_type ? `a ${typeName(catalog.data, d.definition.trigger.device_type)}` : 'a device'} ${geofenceVerb(d.definition.condition, fenceTitle(fences.data, d.definition.trigger.geofence))}`
        : `${typeName(catalog.data, d.definition.trigger.device_type)} ${d.definition.trigger.telemetry} is ${conditionText(d.definition, field?.unit).toLowerCase()}`
    }.`

  const sev = d.definition.severity
  return (
    <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <PageHeader
          title={
            <span className="flex flex-wrap items-center gap-3">
              <span className="font-mono">{name}</span>
              {!d.definition.enabled ? (
                <Badge tone="neutral">Off</Badge>
              ) : d.firing.length > 0 ? (
                <Badge tone={sev === 'critical' ? 'danger' : 'warning'}>{d.firing.length} firing</Badge>
              ) : (
                <Badge tone="neutral">Quiet</Badge>
              )}
            </span>
          }
          description={`${sentence} Watches ${plural(d.devices, 'device')}.`}
          actions={
            <>
              <label className="flex items-center gap-2 text-[14px] text-heading">
                <Switch checked={d.definition.enabled} disabled={enable.isPending} onCheckedChange={(on) => enable.mutate(on)} aria-label="On" />
                {d.definition.enabled ? 'On' : 'Off'}
              </label>
              <Button variant="secondary" onClick={() => setEditing(true)}>
                <PencilIcon aria-hidden="true" />
                Edit
              </Button>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="secondary" size="icon" aria-label={`More for ${name}`}>
                    <EllipsisIcon className="size-4" aria-hidden="true" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem disabled={duplicate.isPending} onSelect={() => duplicate.mutate(d)}>
                    Duplicate
                  </DropdownMenuItem>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem
                    tone="danger"
                    onSelect={() =>
                      void confirm({
                        title: `Delete ${name}?`,
                        description: 'Its open alerts close and its history goes. Devices keep reporting as before.',
                        confirmLabel: 'Delete rule',
                        destructive: true,
                        onConfirm: async () => {
                          await api.deleteRule(slug, name)
                          await qc.invalidateQueries({ queryKey: rulesKey(slug) })
                          navigate(paths.rules(slug))
                        },
                      })
                    }
                  >
                    Delete…
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
            </>
          }
        />

        <Card aria-labelledby="rule-flow" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-5 py-3">
            <span className="flex items-baseline gap-2">
              <h2 id="rule-flow" className="m-0 text-[15px] font-medium text-heading">
                Flow
              </h2>
              <span className="text-[13px] text-muted-foreground">
                {nodes} steps{dirty ? ' · unsaved changes' : ''}
              </span>
            </span>
            <span className="flex flex-wrap items-center gap-2">
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="sm" disabled={def.actions.length >= 10}>
                    <PlusIcon className="size-3.5" aria-hidden="true" />
                    Add action
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem onSelect={() => addAction({ type: 'open_alert', title: '' })}>Open alert</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => addAction({ type: 'notify', channel: 'email', to: '' })}>Send a message</DropdownMenuItem>
                  <DropdownMenuItem onSelect={() => addAction({ type: 'webhook', event: 'rule.fired' })}>Call webhooks</DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenu>
              {dirty ? (
                <>
                  <Button variant="secondary" size="sm" onClick={() => setDraft(null)}>
                    Discard
                  </Button>
                  <Button size="sm" disabled={save.isPending} onClick={() => save.mutate(def)}>
                    {save.isPending ? 'Saving…' : `Save as version ${d.version + 1}`}
                  </Button>
                </>
              ) : null}
            </span>
          </div>
          <div className="p-3">
            <Flow def={def} d={d} catalog={catalog.data} fences={fences.data} selected={node} onSelect={setNode} />
          </div>
          {save.error ? (
            <div className="px-5 pb-3">
              <Alert tone="danger">{errorMessage(save.error)}</Alert>
            </div>
          ) : null}
          <section aria-labelledby="rule-node" className="border-t border-divider bg-inner/40 px-5 py-4">
            <div className="mb-3 flex items-baseline justify-between gap-3">
              <h3 id="rule-node" className="m-0 text-[14px] font-medium text-heading">
                {nodeLabel}
              </h3>
              <span className="text-[12.5px] text-muted-foreground">Step {nodeIndex} · pick another step in the flow to change it</span>
            </div>
            <div className="max-w-[640px]">
              <NodeEditor
                def={def}
                d={d}
                catalog={catalog.data}
                fences={fences.data}
                node={node}
                change={change}
                onRemove={(i) => {
                  change((r) => ({ ...r, actions: r.actions.filter((_, j) => j !== i) }))
                  setNode('group')
                }}
              />
            </div>
          </section>
        </Card>

        <FiringCard d={d} />
        <TestCard key={d.version} def={def} name={name} />
      </div>

      <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[340px] lg:border-l lg:border-divider lg:pl-8">
        <section className="flex flex-col gap-3">
          <h2 className="m-0 text-[12px] font-medium text-faint">Rule file</h2>
          <div className="overflow-hidden rounded-lg border border-border bg-inner">
            <div className="flex items-center justify-between gap-2 border-b border-divider py-1.5 pr-1.5 pl-3.5">
              <span className="min-w-0 truncate font-mono text-[12.5px] text-heading">rules/{name}.toml</span>
              <CopyButton text={d.source} label={`rules/${name}.toml`} />
            </div>
            {dirty ? <p className="m-0 border-b border-divider px-3.5 py-2 text-[12.5px] text-warning">The flow has unsaved changes; this is the saved file.</p> : null}
            <pre className="m-0 max-h-[560px] overflow-auto px-3.5 py-3 font-mono text-[12px] leading-[1.65] whitespace-pre text-heading">
              <Toml source={d.source} />
            </pre>
          </div>
          <p className="m-0 text-[13px] text-muted-foreground">The flow and this file are the same rule; saving either updates both.</p>
        </section>
        <section className="flex flex-col gap-3">
          <h2 className="m-0 text-[12px] font-medium text-faint">History</h2>
          <ol className="m-0 flex list-none flex-col gap-3 p-0">
            {d.versions.map((v) => (
              <li key={v.version} className="flex items-baseline gap-3">
                <span className="w-7 shrink-0 font-mono text-[13px] text-muted-foreground">v{v.version}</span>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-heading">{v.version === d.version ? 'Current' : v.changed_by}</div>
                  <div className="text-[13px] text-muted-foreground">
                    {formatDateTime(v.changed_at)}
                    {v.version === d.version ? ` · ${v.changed_by}` : ''}
                  </div>
                </div>
                {v.version === d.version ? null : (
                  <Button variant="ghost" size="sm" onClick={() => setVersion(v.version)}>
                    Compare
                  </Button>
                )}
              </li>
            ))}
          </ol>
        </section>
      </aside>

      {editing ? <EditFileDialog d={d} onClose={() => setEditing(false)} /> : null}
      {version != null ? <VersionDialog d={d} version={version} onClose={() => setVersion(null)} /> : null}
    </div>
  )
}

export function Rules() {
  const { name } = useParams()
  return name ? <RuleView key={name} name={name} /> : <RuleList />
}
