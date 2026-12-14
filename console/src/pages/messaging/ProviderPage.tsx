import { useQueryClient } from '@tanstack/react-query'
import { ArrowLeftIcon, ArrowRightIcon, ChevronDownIcon, LockIcon, UploadIcon } from 'lucide-react'
import { useRef, useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate, useParams, useSearchParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { NumberBadge, WhatsappOff, WhatsappPanel } from '@/components/messaging/whatsapp'
import { PageHeader } from '@/components/layout/PageHeader'
import { SecretOnce } from '@/components/SecretOnce'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import {
  type Channel,
  errorMessage,
  type MessageProvider,
  type MessagingOverview,
  type ProviderKind,
  type ProviderRole,
} from '@/lib/api'
import { FLOOR_DOCS } from '@/lib/floor'
import { paths } from '@/lib/paths'
import { CHANNELS, formatPhone, isKind, KINDS, kindsOf, newSigningSecret, type Setting } from '@/lib/providers'
import { keys, useAddProvider, useMessaging, useRemoveProvider, useUpdateProvider, useWhatsappNumber } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn } from '@/lib/utils'

function Back({ slug }: { slug: string }) {
  return (
    <Link to={paths.providers(slug)} className="inline-flex items-center gap-1.5 self-start text-[14px] font-medium no-underline">
      <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
      Providers
    </Link>
  )
}

/** Messages › Providers › Add: every service, by channel. */
export function ProviderNew() {
  const slug = useProjectSlug() ?? ''
  const [params] = useSearchParams()
  const only = params.get('channel')
  const channels = CHANNELS.filter((c) => !only || c.channel === only)
  const messaging = useMessaging(slug)
  return (
    <>
      <Back slug={slug} />
      <PageHeader
        title="Add a provider"
        description="Choose the service this project sends through. You'll give its settings next; keys are kept encrypted and never shown again."
      />
      {channels.map((c) => (
        <section key={c.channel} aria-labelledby={`pn-${c.channel}`} className="flex flex-col gap-3">
          <h2 id={`pn-${c.channel}`} className="m-0 text-[13px] font-medium tracking-[0.06em] text-muted-foreground uppercase">
            {c.title}
          </h2>
          {c.channel === 'whatsapp' && messaging.data && !messaging.data.whatsapp ? (
            <WhatsappOff />
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-3">
              {kindsOf(c.channel).map((k) => (
                <Link
                  key={k}
                  to={paths.providerAdd(slug, k)}
                  className="group flex items-start gap-3.5 rounded-2xl border border-border bg-card p-4 text-inherit no-underline transition-colors hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] hover:bg-inner focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
                >
                  <ProviderLogo kind={k} size="lg" />
                  <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="flex items-center justify-between gap-2 text-[15px] font-medium text-heading">
                      {KINDS[k].label}
                      <ArrowRightIcon
                        className="size-4 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100"
                        aria-hidden="true"
                      />
                    </span>
                    <span className="text-[14px] leading-snug text-subtle">{KINDS[k].blurb}</span>
                  </span>
                </Link>
              ))}
            </div>
          )}
        </section>
      ))}
    </>
  )
}

function FileButton({ accept, onText }: { accept: string; onText: (t: string) => void }) {
  const ref = useRef<HTMLInputElement>(null)
  return (
    <>
      <input
        ref={ref}
        type="file"
        accept={accept}
        className="sr-only"
        tabIndex={-1}
        onChange={async (e) => {
          const f = e.target.files?.[0]
          if (f) onText(await f.text())
          e.target.value = ''
        }}
      />
      <Button variant="secondary" size="sm" type="button" onClick={() => ref.current?.click()}>
        <UploadIcon className="size-4" />
        Choose the {accept} file
      </Button>
    </>
  )
}

const SENDER = new Set(['from_email', 'from_name', 'reply_to'])

function SettingInput({
  s,
  value,
  kept,
  onChange,
}: {
  s: Setting
  value: string
  kept: boolean
  onChange: (v: string) => void
}) {
  const id = `pf-${s.name}`
  const placeholder = kept ? 'Saved. Leave empty to keep it.' : s.placeholder
  return (
    <Field label={s.required ? s.label : `${s.label} (optional)`} htmlFor={id} hint={s.hint}>
      {s.choices ? (
        <Select id={id} value={value} onValueChange={onChange} placeholder="Choose…" options={s.choices} />
      ) : s.file ? (
        <div className="flex flex-col gap-2">
          <Textarea
            id={id}
            data-agent-secret={s.secret ? '' : undefined}
            value={value}
            onChange={(e) => onChange(e.target.value)}
            placeholder={kept ? placeholder : `Paste the ${s.file} file, or choose it.`}
            spellCheck={false}
            autoComplete="off"
            className="min-h-28"
          />
          <div>
            <FileButton accept={s.file} onText={onChange} />
          </div>
        </div>
      ) : (
        <Input
          id={id}
          type={s.secret ? 'password' : s.number ? 'number' : 'text'}
          inputMode={s.number ? 'numeric' : undefined}
          autoComplete={s.secret ? 'new-password' : 'off'}
          spellCheck={false}
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          className={s.secret || /(_id|sid|token)$/.test(s.name) ? 'font-mono' : undefined}
        />
      )}
    </Field>
  )
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-4 border-t border-divider pt-5 first:border-t-0 first:pt-0">
      <h3 className="m-0 text-[15px] font-medium text-heading">{title}</h3>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-4">{children}</div>
    </div>
  )
}

function Form({ slug, kind, editing, providers }: { slug: string; kind: ProviderKind; editing?: MessageProvider; providers: MessageProvider[] }) {
  const navigate = useNavigate()
  const qc = useQueryClient()
  const add = useAddProvider()
  const update = useUpdateProvider()
  const remove = useRemoveProvider()
  const spec = KINDS[kind]
  const whatsapp = kind === 'openwa'
  // A WhatsApp number's state, polled while its page is open.
  const live = useWhatsappNumber(slug, editing?.id ?? '', whatsapp && !!editing)
  const number = live.data ?? editing?.whatsapp ?? undefined
  const [advanced, setAdvanced] = useState(false)
  const [removing, setRemoving] = useState(false)
  const channel: Channel = spec.channel
  const hasMain = providers.some((p) => p.channel === channel && p.role === 'main' && p.id !== editing?.id)
  const [name, setName] = useState(editing?.name ?? spec.label)
  const [role, setRole] = useState<ProviderRole>(editing?.role ?? (hasMain && channel !== 'push' ? 'backup' : 'main'))
  const [values, setValues] = useState<Record<string, string>>(() => {
    if (!editing) return { ...spec.defaults }
    return Object.fromEntries(Object.entries(editing.settings).map(([k, v]) => [k, String(v)]))
  })
  // The endpoint's signing secret, made here and shown once.
  const [signing] = useState(() => (editing ? '' : newSigningSecret()))
  const [added, setAdded] = useState<MessageProvider | null>(null)
  const err = add.error ?? update.error
  const pending = add.isPending || update.isPending
  const set = (k: string) => (v: string) => setValues((x) => ({ ...x, [k]: v }))

  const missing = spec.settings.filter((s) => s.required && !values[s.name]?.trim() && !(s.secret && editing?.secrets.includes(s.name)))
  const twilioFrom = kind !== 'twilio' || !!(values.from?.trim() || values.messaging_service_sid?.trim())
  const valid = name.trim() && missing.length === 0 && twilioFrom

  const groups: [string, Setting[]][] = [
    [whatsapp ? 'Number' : 'Connection', spec.settings.filter((s) => !s.secret && !s.advanced && !SENDER.has(s.name))],
    ['Keys', spec.settings.filter((s) => s.secret)],
    ['Sender', spec.settings.filter((s) => SENDER.has(s.name))],
  ]

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!valid) return
    const settings: Record<string, string | number> = {}
    const secrets: Record<string, string> = {}
    for (const s of spec.settings) {
      const v = values[s.name]?.trim()
      // What's set once (a number's OpenWA session) stays as it is.
      if (!v || (editing && s.advanced)) continue
      if (s.secret) secrets[s.name] = values[s.name]
      else settings[s.name] = s.number ? Number(v) : v
    }
    // What the server read from a key (Firebase's project and client email) stays as it is.
    if (editing && kind === 'fcm' && !secrets.service_account) {
      for (const k of ['project_id', 'client_email']) if (editing.settings[k] != null) settings[k] = editing.settings[k]
    }
    if (!editing && kind === 'webhook') secrets.signing_secret = signing
    const body = { name: name.trim(), role, settings, secrets }
    const p = await (editing
      ? update.mutateAsync({ slug, id: editing.id, body })
      : add.mutateAsync({ slug, body: { ...body, kind } })
    ).catch(() => null)
    if (!p) return
    if (!editing && whatsapp) {
      // Straight on to linking the phone, on the number's own page.
      qc.setQueryData<MessagingOverview>(keys.providers(slug), (o) => (o ? { ...o, providers: [...o.providers, p] } : o))
      navigate(paths.provider(slug, p.id), { replace: true })
      return
    }
    if (!editing && kind === 'webhook') setAdded(p)
    else navigate(`${paths.providers(slug)}${editing ? '' : `?test=${encodeURIComponent(p.id)}`}`)
  }

  const addLabel = kind === 'webhook' ? 'your own endpoint' : spec.label
  const title = editing ? editing.name : `Add ${addLabel}`

  if (added) {
    return (
      <>
        <Back slug={slug} />
        <PageHeader title={`${added.name} is added`} leading={<ProviderLogo kind={kind} host={values.host} name={added.name} size="lg" />} />
        <Card className="max-w-[680px]">
          <CardHeader>
            <CardTitle>Your endpoint&apos;s signing secret</CardTitle>
          </CardHeader>
          <CardContent className="flex flex-col gap-4">
            <p className="m-0 text-[14px] text-subtle">
              Check each request&apos;s <span className="font-mono">Floor-Signature</span> header with it: <span className="font-mono">v1</span> is
              the hex HMAC-SHA256 of <span className="font-mono">t</span>, a dot and the body.
            </p>
            <SecretOnce secret={signing} note="Copy it now: Floor won’t show it again." />
            <div>
              <Button onClick={() => navigate(`${paths.providers(slug)}?test=${encodeURIComponent(added.id)}`)}>Done</Button>
            </div>
          </CardContent>
        </Card>
      </>
    )
  }

  return (
    <>
      <Back slug={slug} />
      <PageHeader
        title={title}
        leading={<ProviderLogo kind={kind} host={values.host} name={editing?.name} size="lg" />}
        description={
          editing && number ? (
            <span className="flex flex-wrap items-center gap-2">
              <span className="font-mono">{formatPhone(number.phone) ?? 'Not linked yet'}</span>
              <span aria-hidden="true">·</span>
              <NumberBadge n={number} />
            </span>
          ) : editing ? (
            `${spec.label} · ${CHANNELS.find((c) => c.channel === channel)?.title}`
          ) : (
            spec.blurb
          )
        }
      />
      <div className="@container flex flex-wrap items-start gap-5">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-4">
          {editing && number ? <WhatsappPanel slug={slug} p={editing} n={number} /> : null}
          <form onSubmit={submit} noValidate className="flex min-w-0 flex-col gap-4">
            <Card>
              <CardContent className="flex flex-col gap-5 px-6 py-5">
                <Section title="Details">
                  <Field label="Name" htmlFor="pf-name" hint="How it shows here and in the message log.">
                    <Input id="pf-name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
                  </Field>
                  <Field
                    label={channel === 'push' ? 'Sends' : 'Role'}
                    htmlFor="pf-role"
                    hint={
                      channel === 'push'
                        ? 'One provider per service sends.'
                        : role === 'main' && hasMain
                          ? 'The current main becomes the backup.'
                          : role === 'backup'
                            ? 'Used when the main can’t be reached.'
                            : undefined
                    }
                  >
                    <Select
                      id="pf-role"
                      value={role}
                      onValueChange={(v) => setRole(v as ProviderRole)}
                      options={
                        channel === 'push'
                          ? [
                              { value: 'main', label: 'On' },
                              { value: 'off', label: 'Off' },
                            ]
                          : [
                              { value: 'main', label: 'Main' },
                              { value: 'backup', label: 'Backup' },
                              { value: 'off', label: 'Off' },
                            ]
                      }
                    />
                  </Field>
                </Section>
                {groups
                  .filter(([, list]) => list.length)
                  .map(([t, list]) => (
                    <Section key={t} title={t}>
                      {list.map((s) => (
                        <div key={s.name} className={cn(s.file ? 'col-span-full' : undefined)}>
                          <SettingInput
                            s={s}
                            value={values[s.name] ?? ''}
                            kept={!!(s.secret && editing?.secrets.includes(s.name))}
                            onChange={set(s.name)}
                          />
                        </div>
                      ))}
                    </Section>
                  ))}
                {!editing && spec.settings.some((s) => s.advanced) ? (
                  <div className="flex flex-col gap-4 border-t border-divider pt-5">
                    <button
                      type="button"
                      aria-expanded={advanced}
                      aria-controls="pf-advanced"
                      onClick={() => setAdvanced((a) => !a)}
                      className="inline-flex cursor-pointer items-center gap-1.5 self-start border-0 bg-transparent p-0 text-[15px] font-medium text-heading"
                    >
                      Advanced
                      <ChevronDownIcon className={cn('size-4 transition-transform', advanced && 'rotate-180')} aria-hidden="true" />
                    </button>
                    {advanced ? (
                      <div id="pf-advanced" className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-4">
                        {spec.settings
                          .filter((s) => s.advanced)
                          .map((s) => (
                            <SettingInput key={s.name} s={s} value={values[s.name] ?? ''} kept={false} onChange={set(s.name)} />
                          ))}
                      </div>
                    ) : null}
                  </div>
                ) : null}
                {!twilioFrom ? <p className="m-0 text-[14px] text-subtle">Give a From number or a Messaging Service SID.</p> : null}
              </CardContent>
            </Card>
            {err ? <Alert tone="danger">{errorMessage(err)}</Alert> : null}
            <div className="flex flex-wrap items-center justify-end gap-2.5">
              {editing && whatsapp ? (
                <Button variant="danger-outline" className="mr-auto" onClick={() => setRemoving(true)}>
                  Remove number
                </Button>
              ) : null}
              <Button variant="secondary" onClick={() => navigate(paths.providers(slug))}>
                Cancel
              </Button>
              <Button type="submit" disabled={!valid || pending}>
                {pending
                  ? 'Saving…'
                  : editing
                    ? 'Save changes'
                    : kind === 'webhook'
                      ? 'Add endpoint'
                      : whatsapp
                        ? 'Add and link the phone'
                        : `Add ${spec.label}`}
              </Button>
            </div>
          </form>
        </div>

        <aside aria-label="Where these come from" className={cn(
            'flex min-w-0 flex-[1_1_280px] flex-col gap-4 @min-[860px]:sticky @min-[860px]:top-4',
            !editing && '@max-[859px]:order-first',
          )}>
          <Card>
            <CardHeader>
              <CardTitle>Before you start</CardTitle>
            </CardHeader>
            <CardContent>
              <ol className="m-0 flex list-none flex-col gap-3 p-0 text-[14px] text-foreground">
                {spec.steps.map((s, i) => (
                  <li key={i} className="flex gap-3">
                    <span className="inline-flex size-[22px] shrink-0 items-center justify-center rounded-full bg-muted text-[12px] font-medium text-heading">
                      {i + 1}
                    </span>
                    <span>{s}</span>
                  </li>
                ))}
              </ol>
            </CardContent>
          </Card>
          {spec.risk ? <Alert tone="warning">{spec.risk}</Alert> : null}
          {whatsapp ? (
            <p className="m-0 rounded-2xl border border-border bg-card px-4 py-3.5 text-[14px] text-subtle">
              Replies to the number show in the message log and reach the product as{' '}
              <span className="font-mono">message.received</span> webhooks.{' '}
              <a href={`${FLOOR_DOCS}/services/messages`} target="_blank" rel="noopener" className="font-medium">
                How sending works
              </a>
            </p>
          ) : (
            <div className="flex gap-3 rounded-2xl border border-border bg-card px-4 py-3.5 text-[14px] text-subtle">
              <LockIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span>
                Keys are encrypted with Floor&apos;s master key and never shown again, here or through the API. Once it&apos;s saved,
                send a test to check it works.{' '}
                <a href={`${FLOOR_DOCS}/services/messages`} target="_blank" rel="noopener" className="font-medium">
                  How sending works
                </a>
              </span>
            </div>
          )}
        </aside>
      </div>
      {editing && whatsapp ? (
        <ConfirmDialog
          open={removing}
          onOpenChange={setRemoving}
          title={`Remove ${editing.name}?`}
          description="Floor logs the phone out of WhatsApp and stops using the number. Its messages stay in the log."
          confirmLabel="Remove number"
          onConfirm={async () => {
            await remove.mutateAsync({ slug, id: editing.id })
            navigate(paths.providers(slug), { replace: true })
          }}
        />
      ) : null}
    </>
  )
}

/** Messages › Providers › Add <service>, or one provider's settings. */
export function ProviderForm() {
  const slug = useProjectSlug() ?? ''
  const { kind, id } = useParams()
  const q = useMessaging(slug)
  const editing = id ? q.data?.providers.find((p) => p.id === id) : undefined
  if (q.error) return <Alert tone="danger">{errorMessage(q.error)}</Alert>
  if (!q.data) return <p className="text-muted-foreground">Loading…</p>
  if (id && !editing) {
    return (
      <>
        <Back slug={slug} />
        <p className="m-0 text-subtle">That provider isn&apos;t here any more.</p>
      </>
    )
  }
  const k = editing?.kind ?? (isKind(kind) ? kind : undefined)
  if (!k) {
    return (
      <>
        <Back slug={slug} />
        <p className="m-0 text-subtle">Floor doesn&apos;t know that service.</p>
      </>
    )
  }
  if (k === 'openwa' && !editing && !q.data.whatsapp) {
    return (
      <>
        <Back slug={slug} />
        <PageHeader title="Add a WhatsApp number" leading={<ProviderLogo kind={k} size="lg" />} />
        <WhatsappOff />
      </>
    )
  }
  return <Form key={editing?.id ?? k} slug={slug} kind={k} editing={editing} providers={q.data.providers} />
}
