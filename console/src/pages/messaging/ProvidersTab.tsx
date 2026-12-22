import { BellRingIcon, EllipsisIcon, MailIcon, MessageCircleIcon, MessageSquareTextIcon, PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate, useSearchParams } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LoadErrorCard } from '@/components/layout/LoadError'
import { MessagingHeader } from '@/components/messaging/shared'
import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { NumberBadge, SentThisWeek } from '@/components/messaging/whatsapp'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Field, Input } from '@/components/ui/input'
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Channel, errorMessage, type Message, type MessageProvider, type MessagingOverview } from '@/lib/api'
import { paths } from '@/lib/paths'
import { type ChannelInfo, CHANNELS, KINDS, kindsOf, summary } from '@/lib/providers'
import { useMessaging, useRemoveProvider, useTestProvider, useUpdateProvider } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatWhen } from '@/lib/utils'

const ICONS = {
  email: MailIcon,
  sms: MessageSquareTextIcon,
  whatsapp: MessageCircleIcon,
  push: BellRingIcon,
} as const
const ORDER = ['main', 'backup', 'off']

function roleBadge(p: MessageProvider) {
  if (p.channel === 'push') return p.role === 'off' ? <Badge tone="neutral">Off</Badge> : <Badge tone="brand">On</Badge>
  if (p.role === 'main') return <Badge tone="brand">Main</Badge>
  if (p.role === 'backup') return <Badge tone="info">Backup</Badge>
  return <Badge tone="neutral">Off</Badge>
}

function Health({ p }: { p: MessageProvider }) {
  const [dot, text] = p.check_error
    ? ['bg-destructive', `Test failed ${p.checked_at ? formatWhen(p.checked_at) : ''}`]
    : p.checked_at
      ? ['bg-success', `Worked ${formatWhen(p.checked_at)}`]
      : ['bg-faint', 'Not tested yet']
  return (
    <span className={cn('inline-flex items-center gap-2 text-[14px] whitespace-nowrap', p.check_error ? 'text-destructive' : 'text-subtle')}>
      <span aria-hidden="true" className={cn('size-2 rounded-full', dot)} />
      {text}
    </span>
  )
}

/** A WhatsApp number that's linked and not stopped: a test can go out through it. */
function canSend(p: MessageProvider) {
  const s = p.whatsapp?.status
  return !s || s === 'connected' || s === 'flagged'
}

function TestDialog({ open, onOpenChange, slug, p }: { open: boolean; onOpenChange: (o: boolean) => void; slug: string; p: MessageProvider }) {
  const test = useTestProvider()
  const c = CHANNELS.find((x) => x.channel === p.channel) ?? CHANNELS[0]
  const [to, setTo] = useState('')
  const [result, setResult] = useState<Message | null>(null)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[480px]">
        <DialogHeader>
          <div className="flex items-center gap-3">
            <ProviderLogo kind={p.kind} host={String(p.settings.host ?? '')} name={p.name} />
            <DialogTitle>Send a test</DialogTitle>
          </div>
          <DialogDescription>
            One short message through {p.name} alone, now. It shows in the message log.
            {p.channel === 'whatsapp'
              ? ' Meta delivers free text only to someone who messaged the number in the last 24 hours: message it first from the phone you test with.'
              : null}
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={async (e) => {
            e.preventDefault()
            if (!to.trim()) return
            setResult(null)
            const m = await test.mutateAsync({ slug, id: p.id, to: to.trim() }).catch(() => null)
            if (m) setResult(m)
          }}
        >
          <Field label="Send to" htmlFor="pv-test-to" hint={c.toHint}>
            <Input id="pv-test-to" value={to} onChange={(e) => setTo(e.target.value)} placeholder={c.to} autoComplete="off" autoFocus />
          </Field>
          {result ? (
            result.status === 'failed' ? (
              <Alert tone="danger">It didn’t go: {result.error ?? 'the provider refused it'}.</Alert>
            ) : (
              <Alert tone="info">{p.name} took it. Check that it arrived.</Alert>
            )
          ) : null}
          {test.error ? <Alert tone="danger">{errorMessage(test.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              {result ? 'Done' : 'Not now'}
            </Button>
            <Button type="submit" disabled={!to.trim() || test.isPending}>
              {test.isPending ? 'Sending…' : 'Send test'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** A channel with no provider of its own: what sends instead, and the services to add. */
function Empty({ c, o, slug }: { c: ChannelInfo; o: MessagingOverview; slug: string }) {
  const b = o.builtin_email
  const builtin = c.channel === 'email' && b.available && b.monthly_limit > 0
  const pct = builtin ? Math.min(100, (b.used_this_month / b.monthly_limit) * 100) : 0
  return (
    <div className="flex flex-col gap-4">
      {builtin ? (
        <div className="flex flex-col gap-2">
          <p className="m-0 text-[14px] text-subtle">
            Until you add one, email goes out through Floor&apos;s built-in sender
            {b.from ? (
              <>
                {' '}
                as <span className="font-medium text-heading">{b.from}</span>
              </>
            ) : null}
            , for getting started.
          </p>
          <div className="flex items-center gap-3">
            <div className="h-1.5 max-w-[280px] flex-1 overflow-hidden rounded-full bg-muted" aria-hidden="true">
              <div className={cn('h-full rounded-full', pct >= 90 ? 'bg-destructive' : 'bg-brand')} style={{ width: `${pct}%` }} />
            </div>
            <span className="text-[13px] text-muted-foreground">
              {b.used_this_month.toLocaleString('en-US')} of {b.monthly_limit.toLocaleString('en-US')} this month
            </span>
          </div>
        </div>
      ) : (
        <p className="m-0 text-[14px] text-subtle">
          {c.channel === 'email'
            ? 'No email provider yet. Add one to send email.'
            : c.channel === 'sms'
              ? 'No SMS provider yet. Add one to send texts and phone sign-in codes.'
              : c.channel === 'whatsapp'
                ? 'No WhatsApp number yet. Add one to send WhatsApp messages and get the replies.'
                : o.builtin_push
                  ? 'Expo tokens go through Floor’s own Expo access. Add Firebase or Apple for native apps’ own tokens.'
                  : 'No push provider yet.'}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {kindsOf(c.channel).map((k) => (
          <Link
            key={k}
            to={paths.providerAdd(slug, k)}
            className="inline-flex items-center gap-2.5 rounded-xl border border-border bg-card py-1.5 pr-3.5 pl-1.5 text-[14px] font-medium text-heading no-underline hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] hover:bg-inner"
          >
            <ProviderLogo kind={k} size="sm" />
            {KINDS[k].label}
          </Link>
        ))}
      </div>
    </div>
  )
}

export function ProvidersTab() {
  const slug = useProjectSlug() ?? ''
  const navigate = useNavigate()
  const [params, setParams] = useSearchParams()
  const q = useMessaging(slug)
  const update = useUpdateProvider()
  const remove = useRemoveProvider()
  const [removing, setRemoving] = useState<MessageProvider | null>(null)
  const [removeOpen, setRemoveOpen] = useState(false)
  const o = q.data
  // ?test=<id>: just added, offer a test send.
  const [testId, setTestId] = useState<string | null>(() => params.get('test'))
  const testing = o?.providers.find((p) => p.id === testId)
  const closeTest = () => {
    setTestId(null)
    if (params.has('test')) setParams({}, { replace: true })
  }
  const setRole = (p: MessageProvider, role: MessageProvider['role']) => update.mutate({ slug, id: p.id, body: { role } })

  return (
    <div className="flex flex-col gap-6">
      <MessagingHeader
        title="Providers"
        description="The services this project's email, SMS, WhatsApp and push go out through. If the main one can't be reached, Floor tries the backup."
        actions={
          <Button onClick={() => navigate(paths.providerNew(slug))}>
            <PlusIcon className="size-4" />
            Add provider
          </Button>
        }
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {q.isLoadingError ? <LoadErrorCard error={q.error} what="the providers" /> : null}
          {update.error ? <Alert tone="danger">{errorMessage(update.error)}</Alert> : null}
          {q.isPending
            ? [0, 1, 2].map((i) => (
                <Card key={i} className="gap-0 overflow-hidden p-0">
                  <SkeletonRows rows={3} />
                </Card>
              ))
            : null}
          {o
            ? CHANNELS.map((c) => {
                const Icon = ICONS[c.channel as Channel]
                const list = o.providers.filter((p) => p.channel === c.channel).sort((a, b) => ORDER.indexOf(a.role) - ORDER.indexOf(b.role))
                const noMain = c.channel !== 'push' && list.length > 0 && !list.some((p) => p.role === 'main')
                return (
                  <Card key={c.channel} aria-labelledby={`pv-${c.channel}`} className="gap-0 overflow-hidden p-0">
                    <CardHeader className="items-center border-b border-divider px-4 py-3.5">
                      <div className="flex min-w-0 items-center gap-3">
                        <span className="inline-flex size-9 shrink-0 items-center justify-center rounded-[10px] bg-card text-heading shadow-[0_0_0_1px_var(--color-border)]">
                          <Icon className="size-[18px]" aria-hidden="true" />
                        </span>
                        <div className="flex min-w-0 flex-col">
                          <h2 id={`pv-${c.channel}`} className="m-0 text-[15px] font-medium text-heading">
                            {c.title}
                          </h2>
                          <p className="m-0 text-[14px] text-muted-foreground">{c.blurb}</p>
                        </div>
                      </div>
                      {list.length ? (
                        <Button
                          variant="secondary"
                          size="sm"
                          onClick={() => navigate(c.channel === 'whatsapp' ? paths.providerAdd(slug, 'whatsapp_cloud') : paths.providerNew(slug, c.channel))}
                        >
                          <PlusIcon className="size-4" />
                          Add
                        </Button>
                      ) : null}
                    </CardHeader>
                    <CardContent className={list.length ? 'p-0' : 'px-4 py-4'}>
                      {list.length ? (
                        <ul className="m-0 list-none divide-y divide-divider p-0">
                          {list.map((p) => (
                            <li key={p.id} className={cn('flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3.5', p.role === 'off' && 'opacity-70')}>
                              <Link to={paths.provider(slug, p.id)} className="flex min-w-0 flex-[1_1_280px] items-center gap-3.5 text-inherit no-underline">
                                <ProviderLogo kind={p.kind} host={String(p.settings.host ?? '')} name={p.name} />
                                <span className="flex min-w-0 flex-col gap-0.5">
                                  <span className="flex flex-wrap items-center gap-2">
                                    <span className="font-medium break-words text-heading">{p.name}</span>
                                    {roleBadge(p)}
                                  </span>
                                  <span className="text-[14px] break-all text-muted-foreground">
                                    {p.name === KINDS[p.kind].label ? '' : `${KINDS[p.kind].label} · `}
                                    {summary(p)}
                                  </span>
                                  {p.check_error ? (
                                <span className="line-clamp-2 text-[13px] break-words text-destructive" title={p.check_error}>
                                  {p.check_error}
                                </span>
                              ) : null}
                                </span>
                              </Link>
                              {p.whatsapp ? (
                                <span className="flex flex-wrap items-center gap-x-4 gap-y-2">
                                  <NumberBadge n={p.whatsapp} />
                                  {canSend(p) ? <SentThisWeek n={p.whatsapp} /> : null}
                                </span>
                              ) : (
                                <Health p={p} />
                              )}
                              <div className="ml-auto flex items-center gap-1">
                                {p.whatsapp && !canSend(p) ? (
                                  <Button variant="secondary" size="sm" onClick={() => navigate(paths.provider(slug, p.id))}>
                                    Open
                                  </Button>
                                ) : (
                                  <Button variant="secondary" size="sm" onClick={() => setTestId(p.id)}>
                                    Send test
                                  </Button>
                                )}
                                <DropdownMenu>
                                  <DropdownMenuTrigger asChild>
                                    <Button variant="ghost" size="icon" aria-label={`Actions for ${p.name}`}>
                                      <EllipsisIcon className="size-4" />
                                    </Button>
                                  </DropdownMenuTrigger>
                                  <DropdownMenuContent align="end">
                                    <DropdownMenuItem onSelect={() => navigate(paths.provider(slug, p.id))}>
                                      {p.whatsapp ? 'Open number' : 'Edit settings'}
                                    </DropdownMenuItem>
                                    {p.role !== 'main' ? (
                                      <DropdownMenuItem onSelect={() => setRole(p, 'main')}>{c.channel === 'push' ? 'Turn on' : 'Make main'}</DropdownMenuItem>
                                    ) : null}
                                    {c.channel !== 'push' && p.role !== 'backup' ? (
                                      <DropdownMenuItem onSelect={() => setRole(p, 'backup')}>Make backup</DropdownMenuItem>
                                    ) : null}
                                    {p.role !== 'off' ? <DropdownMenuItem onSelect={() => setRole(p, 'off')}>Turn off</DropdownMenuItem> : null}
                                    <DropdownMenuSeparator />
                                    <DropdownMenuItem
                                      tone="danger"
                                      onSelect={() => {
                                        setRemoving(p)
                                        setRemoveOpen(true)
                                      }}
                                    >
                                      Remove
                                    </DropdownMenuItem>
                                  </DropdownMenuContent>
                                </DropdownMenu>
                              </div>
                            </li>
                          ))}
                          {noMain ? (
                            <li className="px-4 py-3 text-[14px] text-warning-ink">
                              No main provider:{' '}
                              {list.some((p) => p.role === 'backup')
                                ? 'messages go through the backup alone'
                                : c.channel === 'email'
                                  ? 'email goes through Floor’s built-in sender'
                                  : c.channel === 'whatsapp'
                                    ? 'no WhatsApp message can be sent'
                                    : 'no SMS can be sent'}
                              . Make one main.
                            </li>
                          ) : null}
                        </ul>
                      ) : (
                        <Empty c={c} o={o} slug={slug} />
                      )}
                    </CardContent>
                  </Card>
                )
              })
            : null}
        </div>
        <aside className="rail">
          {o ? (
            <section className="flex flex-col gap-2">
              <h3 className="m-0 text-[12px] font-medium text-faint">Floor&apos;s built-in email</h3>
              {o.builtin_email.available ? (
                <>
                  <span className="text-[13.5px] text-muted-foreground">
                    A small monthly allowance for getting started
                    {o.providers.some((p) => p.channel === 'email' && p.role === 'main') ? ', not used while you have a main email provider' : ''}.
                  </span>
                  <dl className="m-0 flex flex-col gap-2">
                    {o.builtin_email.from ? (
                      <div className="flex items-baseline gap-3">
                        <dt className="w-[96px] shrink-0 text-muted-foreground">From</dt>
                        <dd className="m-0 min-w-0 truncate font-mono text-[13px] text-ink">{o.builtin_email.from}</dd>
                      </div>
                    ) : null}
                    <div className="flex items-baseline gap-3">
                      <dt className="w-[96px] shrink-0 text-muted-foreground">This month</dt>
                      <dd className="m-0 text-ink tabular-nums">
                        {o.builtin_email.used_this_month.toLocaleString()} of {o.builtin_email.monthly_limit.toLocaleString()}
                      </dd>
                    </div>
                  </dl>
                </>
              ) : (
                <span className="text-[13.5px] text-muted-foreground">This Floor has none set up, so email needs a provider of the project&apos;s own.</span>
              )}
            </section>
          ) : null}
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Secrets</h3>
            <span className="text-[13.5px] text-muted-foreground">
              API keys are sealed when you save them and never shown again. Edit a provider to replace one.
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">WhatsApp numbers</h3>
            <span className="text-[13.5px] text-muted-foreground">
              Floor checks each number with Meta and shows its state. A flagged number should send less, and only to people who expect it.
            </span>
          </section>
          {o?.builtin_push ? (
            <section className="flex flex-col gap-2">
              <h3 className="m-0 text-[12px] font-medium text-faint">Push</h3>
              <span className="text-[13.5px] text-muted-foreground">
                Expo tokens go through Floor&apos;s own Expo access until you add Expo with your own token.
              </span>
            </section>
          ) : null}
        </aside>
      </div>

      {testing ? <TestDialog key={testing.id} open onOpenChange={(open) => !open && closeTest()} slug={slug} p={testing} /> : null}
      <ConfirmDialog
        open={removeOpen}
        onOpenChange={setRemoveOpen}
        title={`Remove ${removing?.name ?? 'this provider'}?`}
        description={
          removing?.channel === 'whatsapp'
            ? 'Floor stops sending from the number and ignores its webhooks. The number stays yours at Meta; its messages and files stay in the log.'
            : removing?.role === 'main' && removing.channel !== 'push'
              ? 'It’s the main provider: the backup, if there is one, becomes the main. Its keys are deleted.'
              : 'Its keys are deleted, and it sends nothing more.'
        }
        confirmLabel={removing?.channel === 'whatsapp' ? 'Remove number' : 'Remove provider'}
        onConfirm={() => remove.mutateAsync({ slug, id: removing?.id ?? '' })}
      />
    </div>
  )
}
