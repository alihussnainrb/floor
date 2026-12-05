import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input, Textarea } from '@/components/ui/input'
import { toast } from '@/components/ui/toast'
import { type AuthSettings, type Channel, errorMessage, type MessageTemplate } from '@/lib/api'
import { useAuthSettings, useDeleteTemplate, usePutTemplate, useTemplates } from '@/lib/queries'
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
    on: (s) => s.methods.email_code.on,
  },
  {
    name: 'auth_phone_code',
    title: 'Phone code',
    when: 'Sent by WhatsApp when they ask for a code',
    channel: 'whatsapp',
    subject: '',
    text: "{{code}} is your {{product}} code. It works for 10 minutes. Don't share it with anyone.",
    on: (s) => s.methods.phone_code.on,
  },
  {
    name: 'auth_confirm',
    title: 'Confirm your email',
    when: 'After sign-up, before the first sign-in',
    channel: 'email',
    subject: 'Confirm your email for {{product}}',
    text: "Hello {{name}},\n\nConfirm your email to finish making your {{product}} account:\n{{link}}\n\nIf you didn't make one, you can ignore this email.",
    on: (s) => s.methods.email_password.on && s.methods.email_password.confirm_email,
  },
  {
    name: 'auth_reset',
    title: 'Reset password',
    when: 'From "Forgot password"',
    channel: 'email',
    subject: 'Reset your {{product}} password',
    text: "Hello {{name}},\n\nSet a new password for {{product}} here. The link works for an hour.\n{{link}}\n\nIf you didn't ask for it, you can ignore this email; your password stays as it is.",
    on: (s) => s.methods.email_password.on,
  },
  {
    name: 'auth_invite',
    title: 'Invite',
    when: 'When an admin or cx.grant invites them',
    channel: 'email',
    subject: "You're invited to {{product}}",
    text: "Hello {{name}},\n\nYou've been invited to {{product}}. Start here:\n{{link}}",
    on: () => true,
  },
]

const VARS = ['code', 'name', 'link', 'product']

function Editor({ slug, kind, saved }: { slug: string; kind: Kind; saved: MessageTemplate | undefined }) {
  const put = usePutTemplate()
  const del = useDeleteTemplate()
  const start = {
    en: saved?.content.en ?? { subject: kind.subject, text: kind.text },
    ur: saved?.content.ur ?? { subject: '', text: '' },
  }
  const [en, setEn] = useState({ subject: start.en.subject ?? '', text: start.en.text })
  const [ur, setUr] = useState({ subject: start.ur.subject ?? '', text: start.ur.text })
  const [resetting, setResetting] = useState(false)
  const email = kind.channel === 'email'

  return (
    <Card aria-labelledby="amsg-title" className="@container min-w-0 flex-[1_1_420px]">
      <CardHeader>
        <CardTitle id="amsg-title">{kind.title}</CardTitle>
        {saved ? <Badge tone="brand">The product&apos;s own</Badge> : <Badge tone="neutral">Floor&apos;s wording</Badge>}
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        <p className="m-0 text-[14px] text-subtle">
          {email ? 'An email from the project’s own address' : 'A WhatsApp message from the project’s number'}, in English, and
          in Urdu for people who chose it.
        </p>
        {email ? (
          <Field label="Subject" htmlFor="amsg-subject">
            <Input id="amsg-subject" value={en.subject} onChange={(e) => setEn({ ...en, subject: e.target.value })} />
          </Field>
        ) : null}
        <div className="grid gap-4 @2xl:grid-cols-2">
          <Field label="English" htmlFor="amsg-en">
            <Textarea id="amsg-en" rows={9} value={en.text} onChange={(e) => setEn({ ...en, text: e.target.value })} />
          </Field>
          <Field label="اردو" htmlFor="amsg-ur" hint="Optional">
            <Textarea
              id="amsg-ur"
              rows={9}
              lang="ur"
              dir="rtl"
              className="font-urdu leading-[2.1]"
              value={ur.text}
              onChange={(e) => setUr({ ...ur, text: e.target.value })}
            />
          </Field>
        </div>
        <div className="flex flex-wrap items-center gap-2 border-t border-divider pt-4">
          <span className="text-[14px] font-medium text-heading">Fills in</span>
          {VARS.map((v) => (
            <code key={v} className="rounded-md bg-muted px-2 py-1 font-mono text-xs text-heading">
              {`{{${v}}}`}
            </code>
          ))}
          <span className="flex-1" />
          {saved ? (
            <Button variant="secondary" onClick={() => setResetting(true)}>
              Use Floor&apos;s wording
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
      </CardContent>
      <ConfirmDialog
        open={resetting}
        onOpenChange={setResetting}
        title="Go back to Floor's wording?"
        description="The product's own text for this message is removed; Floor's is sent instead."
        confirmLabel="Use Floor's wording"
        onConfirm={() => del.mutateAsync({ slug, name: kind.name })}
      />
    </Card>
  )
}

/** Auth › Messages: what Floor sends a project's users when they sign in. */
export function AuthMessages() {
  // The slug comes from the address, so the first render already asks for this project's own.
  const { project, loading, slug = '' } = useScopedProject()
  const settings = useAuthSettings(slug)
  const templates = useTemplates(slug)
  const [picked, setPicked] = useState<string | null>(null)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  if (settings.error) return <p className="text-destructive">{errorMessage(settings.error)}</p>
  if (!settings.data || templates.isPending) return <p className="text-muted-foreground">Loading…</p>
  const kinds = KINDS.filter((k) => k.on(settings.data))
  const current = kinds.find((k) => k.name === picked) ?? kinds[0]
  const mine = (templates.data ?? []).filter((t) => t.project === slug)

  return (
    <>
      <PageHeader
        title="Messages"
        description={`What Floor sends ${project.name}'s users when they sign in, in the product's name, from its own address or number.`}
      />
      <div className="flex flex-wrap items-start gap-5">
        <nav aria-label="Sign-in messages" className="flex w-full flex-col gap-1.5 sm:w-[280px]">
          {kinds.map((k) => (
            <button
              key={k.name}
              type="button"
              aria-current={k.name === current?.name ? 'page' : undefined}
              onClick={() => setPicked(k.name)}
              className={cn(
                'flex cursor-pointer flex-col gap-0.5 rounded-xl border px-3.5 py-3 text-left',
                k.name === current?.name ? 'border-accent-border bg-accent' : 'border-border bg-white hover:bg-muted',
              )}
            >
              <span className="text-[15px] font-medium text-heading">{k.title}</span>
              <span className="text-[13px] text-subtle">
                {k.when}
                {mine.some((t) => t.name === k.name) ? ' · its own' : ''}
              </span>
            </button>
          ))}
          <p className="m-0 mt-1 text-[13px] text-subtle">Only the messages of methods that are on appear.</p>
        </nav>
        {current ? (
          <Editor key={current.name} slug={slug} kind={current} saved={mine.find((t) => t.name === current.name)} />
        ) : null}
      </div>
    </>
  )
}
