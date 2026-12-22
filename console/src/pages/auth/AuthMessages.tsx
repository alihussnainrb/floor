import { ChevronDownIcon, KeyRoundIcon, MailCheckIcon, MailIcon, SmartphoneIcon, UserPlusIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { LoadErrorPage } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { Card } from '@/components/ui/card'
import { Input, Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { PageSkeleton } from '@/components/ui/skeleton'
import { type AuthSettings, type Channel, errorMessage, type MessageTemplate } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAuthSettings, useDeleteTemplate, useMessaging, usePutTemplate, useTemplates } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

interface Kind {
  name: string
  title: string
  when: string
  channel: Channel
  /** Floor's own wording (what's sent until the product saves its own). */
  subject: string
  text: string
  on: (s: AuthSettings) => boolean
  icon: React.ReactNode
}

// The same wording as crates/auth/src/send.rs, with {{…}} where it fills in.
const KINDS: Kind[] = [
  {
    name: 'auth_email_code',
    title: 'Email code',
    when: 'Sent when they ask for a code',
    channel: 'email',
    subject: 'Your sign-in code: {{code}}',
    text: "Hello {{name}},\n\nYour code for {{product}} is {{code}}. It works for 10 minutes.\n\nIf you didn't ask for it, you can ignore this email.",
    icon: <MailCheckIcon className="size-4" aria-hidden="true" />,
    on: (s) => s.methods.email_code.on,
  },
  {
    name: 'auth_phone_code',
    title: 'Phone code',
    when: 'Sent by SMS when they ask for a code',
    channel: 'sms',
    subject: '',
    text: "{{code}} is your {{product}} code. It works for 10 minutes. Don't share it with anyone.",
    icon: <SmartphoneIcon className="size-4" aria-hidden="true" />,
    on: (s) => s.methods.phone_code.on,
  },
  {
    name: 'auth_confirm',
    title: 'Confirm your email',
    when: 'After sign-up, before the first sign-in',
    channel: 'email',
    subject: 'Confirm your email for {{product}}',
    text: "Hello {{name}},\n\nConfirm your email to finish making your {{product}} account:\n{{link}}\n\nIf you didn't make one, you can ignore this email.",
    icon: <MailIcon className="size-4" aria-hidden="true" />,
    on: (s) => s.methods.email_password.on && s.methods.email_password.confirm_email,
  },
  {
    name: 'auth_reset',
    title: 'Reset password',
    when: 'From "Forgot password"',
    channel: 'email',
    subject: 'Reset your {{product}} password',
    text: "Hello {{name}},\n\nSet a new password for {{product}} here. The link works for an hour.\n{{link}}\n\nIf you didn't ask for it, you can ignore this email; your password stays as it is.",
    icon: <KeyRoundIcon className="size-4" aria-hidden="true" />,
    on: (s) => s.methods.email_password.on,
  },
  {
    name: 'auth_invite',
    title: 'Invite',
    when: 'When an admin or cx.grant invites them',
    channel: 'email',
    subject: "You're invited to {{product}}",
    text: "Hello {{name}},\n\nYou've been invited to {{product}}. Start here:\n{{link}}",
    icon: <UserPlusIcon className="size-4" aria-hidden="true" />,
    on: () => true,
  },
]

const VARS = ['code', 'name', 'link', 'product']

const SAMPLE: Record<string, string> = { code: '481 207', name: 'Sara', link: 'https://lights.yarrel.com/auth/…' }

function fill(t: string, product: string) {
  return t.replace(/\{\{(\w+)\}\}/g, (_, v: string) => (v === 'product' ? product : (SAMPLE[v] ?? v)))
}

function Editor({ slug, product, kind, saved }: { slug: string; product: string; kind: Kind; saved: MessageTemplate | undefined }) {
  const put = usePutTemplate()
  const del = useDeleteTemplate()
  const start = {
    en: saved?.content.en ?? { subject: kind.subject, text: kind.text },
    ur: saved?.content.ur ?? { subject: '', text: '' },
  }
  const [en, setEn] = useState({ subject: start.en.subject ?? '', text: start.en.text })
  const [ur, setUr] = useState({ subject: start.ur.subject ?? '', text: start.ur.text })
  const [lang, setLang] = useState<'en' | 'ur'>('en')
  const [resetting, setResetting] = useState(false)
  const email = kind.channel === 'email'
  const body = lang === 'en' ? en.text : ur.text
  const id = `amsg-${kind.name}`

  return (
    <div className="flex flex-wrap items-start gap-5 px-4 pt-1 pb-5 @min-[640px]/pane:pl-[72px]">
      <div className="flex min-w-[280px] flex-[1_1_380px] flex-col gap-3">
        {email ? (
          <div className="flex flex-col gap-1.5">
            <label htmlFor={`${id}-subject`} className="text-[13px] font-medium text-heading">
              Subject
            </label>
            <Input id={`${id}-subject`} value={en.subject} onChange={(e) => setEn({ ...en, subject: e.target.value })} />
          </div>
        ) : null}
        <div className="flex flex-wrap items-center gap-3">
          <div role="tablist" aria-label="Language" className="flex rounded-full border border-border p-0.5">
            {(
              [
                ['en', 'English'],
                ['ur', 'اردو'],
              ] as const
            ).map(([v, l]) => (
              <button
                key={v}
                type="button"
                role="tab"
                aria-selected={lang === v}
                onClick={() => setLang(v)}
                className={cn(
                  'h-7 cursor-pointer rounded-full border-0 px-3 text-[13px]',
                  lang === v ? 'bg-active font-medium text-heading' : 'bg-transparent text-muted-foreground hover:text-ink',
                  v === 'ur' && 'font-urdu',
                )}
              >
                {l}
              </button>
            ))}
          </div>
          <span className="text-[12.5px] text-faint">Urdu is optional; Floor sends it to people who chose Urdu.</span>
        </div>
        {lang === 'en' ? (
          <Textarea aria-label="English text" rows={8} className="font-mono text-[13px]" value={en.text} onChange={(e) => setEn({ ...en, text: e.target.value })} />
        ) : (
          <Textarea
            aria-label="Urdu text"
            rows={8}
            lang="ur"
            dir="rtl"
            className="font-urdu leading-[2.1]"
            value={ur.text}
            placeholder="اختیاری"
            onChange={(e) => setUr({ ...ur, text: e.target.value })}
          />
        )}
        <div className="flex flex-wrap items-center gap-1.5 text-[12.5px] text-faint">
          Fills in
          {VARS.map((v) => (
            <code key={v} className="font-mono text-[12px] text-muted-foreground">{`{{${v}}}`}</code>
          ))}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-2">
          {saved ? (
            <Button variant="ghost" onClick={() => setResetting(true)}>
              Go back to Floor&apos;s wording
            </Button>
          ) : null}
          <Button
            disabled={put.isPending}
            onClick={async () => {
              const content: Record<string, { subject?: string | null; text: string }> = {
                en: { subject: email ? en.subject : null, text: en.text },
              }
              if (ur.text.trim()) content.ur = { subject: email ? ur.subject || en.subject : null, text: ur.text }
              try {
                await put.mutateAsync({
                  slug,
                  name: kind.name,
                  body: {
                    channel: kind.channel,
                    description: `Auth: ${kind.title.toLowerCase()}`,
                    content,
                    variables: VARS.map((name) => ({ name, required: false, sample: name === 'code' ? '482913' : name })),
                  },
                })
                toast.success(`${kind.title} saved`)
              } catch (e) {
                toast.error('Not saved', errorMessage(e))
              }
            }}
          >
            {put.isPending ? 'Saving…' : 'Save'}
          </Button>
        </div>
      </div>
      <div className="flex min-w-[240px] flex-[1_1_260px] flex-col gap-3 rounded-xl border border-border bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] p-4">
        <div className="flex flex-col gap-0.5 border-b border-divider pb-3">
          <span className="text-[13.5px] font-medium text-heading">{product}</span>
          <span className="text-[12.5px] text-faint">{email ? 'to sara@example.com' : 'to +92 300 0000000'}</span>
        </div>
        {email ? <span className="text-[13.5px] font-medium text-heading">{fill(en.subject, product)}</span> : null}
        {/code/.test(kind.name) ? (
          <span className="rounded-lg bg-active py-3 text-center font-mono text-[22px] tracking-[0.12em] text-heading">{SAMPLE.code}</span>
        ) : null}
        <p
          className={cn('m-0 text-[13px] whitespace-pre-wrap text-muted-foreground', lang === 'ur' && 'font-urdu leading-[2.1]')}
          dir={lang === 'ur' ? 'rtl' : undefined}
        >
          {body.trim() ? fill(body, product) : 'No Urdu yet: people who chose Urdu get the English.'}
        </p>
      </div>
      <ConfirmDialog
        open={resetting}
        onOpenChange={setResetting}
        title="Go back to Floor's wording?"
        description="The product's own text for this message is removed; Floor's is sent instead."
        confirmLabel="Use Floor's wording"
        onConfirm={() => del.mutateAsync({ slug, name: kind.name })}
      />
    </div>
  )
}

function RailProvider({ label, p }: { label: string; p?: { kind: Parameters<typeof ProviderLogo>[0]['kind']; name: string; settings: Record<string, string | number> } }) {
  return (
    <div className="flex flex-col gap-1">
      <span className="text-muted-foreground">{label}</span>
      {p ? (
        <span className="flex items-center gap-2 text-ink">
          <ProviderLogo kind={p.kind} size="sm" host={String(p.settings.host ?? '')} name={p.name} />
          <span className="min-w-0 truncate">{p.name}</span>
        </span>
      ) : (
        <span className="text-faint">None yet</span>
      )}
    </div>
  )
}

/** Auth › Messages: what Floor sends a project's users when they sign in, one row each, opened in place. */
export function AuthMessages() {
  // The slug comes from the address, so the first render already asks for this project's own.
  const { project, loading, slug = '' } = useScopedProject()
  const settings = useAuthSettings(slug)
  const templates = useTemplates(slug)
  const messaging = useMessaging(slug)
  const [open, setOpen] = useState<string | null>(null)
  if (loading || !project) return <PageSkeleton />
  if (settings.isLoadingError) return <LoadErrorPage title="Messages" error={settings.error} what="the messages" />
  if (!settings.data || templates.isPending) return <PageSkeleton />
  const kinds = KINDS.filter((k) => k.on(settings.data))
  const off = KINDS.filter((k) => !k.on(settings.data))
  const mine = (templates.data ?? []).filter((t) => t.project === slug)
  const providers = messaging.data?.providers ?? []
  const pick = (ch: Channel) => providers.find((p) => p.channel === ch && p.role === 'main') ?? providers.find((p) => p.channel === ch && p.role !== 'off')
  const backupSms = providers.find((p) => p.channel === 'sms' && p.role === 'backup')
  const current = open ?? kinds[0]?.name ?? null

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Messages"
        description="What Floor sends when someone signs in, confirms an email, resets a password or is invited, in your product's name. Only methods that are on appear."
      />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Card className="gap-0 overflow-hidden p-0">
            {kinds.map((k) => {
              const saved = mine.find((t) => t.name === k.name)
              const isOpen = current === k.name
              return (
                <div key={k.name} className={cn('border-divider [&:not(:last-child)]:border-b', isOpen && 'bg-[color-mix(in_oklab,var(--primary)_5%,var(--card))]')}>
                  <button
                    type="button"
                    aria-expanded={isOpen}
                    onClick={() => setOpen(isOpen ? '' : k.name)}
                    className="flex w-full cursor-pointer items-center gap-4 border-0 bg-transparent px-4 py-4 text-left hover:bg-active"
                  >
                    <span className="flex size-9 shrink-0 items-center justify-center rounded-lg border border-border bg-active text-muted-foreground">{k.icon}</span>
                    <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <span className="text-[14.5px] font-medium text-heading">{k.title}</span>
                      <span className="text-[12.5px] text-faint">{k.when}</span>
                    </span>
                    {saved ? (
                      <Badge tone="success">Yours</Badge>
                    ) : (
                      <span className="shrink-0 text-[13px] text-muted-foreground max-md:hidden">Floor&apos;s wording</span>
                    )}
                    <ChevronDownIcon className={cn('size-4 text-faint transition-transform', !isOpen && '-rotate-90')} aria-hidden="true" />
                  </button>
                  {isOpen ? <Editor key={k.name} slug={slug} product={project.name} kind={k} saved={saved} /> : null}
                </div>
              )
            })}
          </Card>
          {off.length ? (
            <span className="text-[13px] text-faint">
              Not sent now, because their method is off: {off.map((k) => k.title.toLowerCase()).join(', ')}.{' '}
              <Link to={paths.authMethods(slug)} className="text-muted-foreground">
                Sign-in methods
              </Link>
            </span>
          ) : null}
        </div>

        <aside className="rail">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Sent with</h3>
            <RailProvider label="Email" p={pick('email')} />
            <RailProvider label="SMS" p={pick('sms')} />
            {backupSms ? <span className="text-[13px] text-faint">{backupSms.name} is the SMS backup.</span> : null}
            <Link to={paths.providers(slug)} className="text-[13.5px] text-ink">
              Change in Providers
            </Link>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">How it picks the wording</h3>
            <span className="text-[13.5px] text-muted-foreground">
              Floor sends the product&apos;s own text when it has one, in the person&apos;s language when there is one, and its own wording otherwise. Codes and links are always filled in by Floor.
            </span>
          </section>
        </aside>
      </div>
    </div>
  )
}
