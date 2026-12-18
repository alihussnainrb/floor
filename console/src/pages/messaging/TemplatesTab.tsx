import { ArrowLeftIcon, BellIcon, EllipsisIcon, MailIcon, MessageCircleIcon, PlusIcon, SearchIcon, SmartphoneIcon, XIcon } from 'lucide-react'
import { Link, useNavigate, useParams } from 'react-router'
import { useEffect, useState } from 'react'
import { useUnsavedChanges } from '@/lib/unsaved'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { MessagingHeader } from '@/components/messaging/shared'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox } from '@/components/ui/checkbox'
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
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import {
  type Channel,
  errorMessage,
  type MessageTemplate,
  type PutTemplate,
  type TemplateContent,
  type TemplateVariable,
} from '@/lib/api'
import {
  useDeleteTemplate,
  useProjects,
  usePutTemplate,
  useTemplates,
  useTestTemplate,
} from '@/lib/queries'
import { channelLabel } from '@/lib/providers'
import { usePaneCrumb } from '@/lib/crumb'
import { paths } from '@/lib/paths'
import { useProjectSlug } from '@/lib/scope'
import { cn, formatAgo, formatDate } from '@/lib/utils'

const channelName = channelLabel

/** A WhatsApp message's longest text. */
const WHATSAPP_MAX = 4096

/** Where a test of a channel's template goes, and whether `to` looks like one. */
function recipient(c: Channel) {
  switch (c) {
    case 'email':
      return { placeholder: 'you@example.com', ok: (to: string) => /^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(to) }
    case 'push':
      return { placeholder: 'user:42', ok: (to: string) => to.length > 0 }
    case 'sms':
    case 'whatsapp':
      return { placeholder: '+923005550731', ok: (to: string) => to.replace(/\D/g, '').length >= 8 }
  }
}

const LANGS = [
  { code: 'en', label: 'English' },
  { code: 'ur', label: 'Urdu' },
] as const

/** Same rules as floor-notify: `{{ name }}` markers, unknown ones empty. */
function fill(body: string, vars: Record<string, string>) {
  return body.replace(/\{\{\s*([^}]*?)\s*\}\}/g, (_, name: string) => vars[name] ?? '')
}

function markers(...bodies: (string | null | undefined)[]) {
  const out: string[] = []
  for (const b of bodies)
    for (const m of (b ?? '').matchAll(/\{\{\s*([^}]*?)\s*\}\}/g)) if (m[1] && !out.includes(m[1])) out.push(m[1])
  return out
}

function samples(vars: TemplateVariable[]) {
  return Object.fromEntries(vars.map((v) => [v.name, v.sample]))
}

type Draft = PutTemplate

function draftOf(t: MessageTemplate): Draft {
  return {
    channel: t.channel,
    description: t.description,
    content: structuredClone(t.content),
    variables: structuredClone(t.variables),
  }
}

/** The email as a reader sees it, from the sample values. */
function EmailPreview({ c, lang, vars }: { c: TemplateContent; lang: string; vars: Record<string, string> }) {
  const ur = lang === 'ur'
  return (
    <div
      lang={ur ? 'ur' : undefined}
      dir={ur ? 'rtl' : undefined}
      className={cn(
        'rounded-lg border border-border bg-background px-3 py-2.5 text-[14px] break-words text-heading',
        ur ? 'font-urdu leading-[2.1]' : '',
      )}
    >
      <div className="font-medium">{fill(c.subject ?? '', vars) || '(no subject)'}</div>
      <div className="whitespace-pre-wrap">{fill(c.text, vars)}</div>
      {c.html ? (
        <div dir="ltr" className="mt-1 font-sans text-[12px] text-muted-foreground">
          + HTML version
        </div>
      ) : null}
    </div>
  )
}

/** The notification as a phone shows it, from the sample values. */
function PushPreview({ c, lang, vars }: { c: TemplateContent; lang: string; vars: Record<string, string> }) {
  const ur = lang === 'ur'
  return (
    <div
      lang={ur ? 'ur' : undefined}
      dir={ur ? 'rtl' : undefined}
      className={cn(
        'rounded-2xl border border-border bg-card px-3.5 py-2.5 text-[14px] break-words text-heading shadow-sm',
        ur ? 'font-urdu leading-[2.1]' : '',
      )}
    >
      <div dir="ltr" className="mb-0.5 flex justify-between font-sans text-[12px] text-muted-foreground">
        <span>The product&apos;s app</span>
        <span>now</span>
      </div>
      {c.subject ? <div className="font-medium">{fill(c.subject, vars)}</div> : null}
      <div className="whitespace-pre-wrap">{fill(c.text, vars) || '(empty)'}</div>
    </div>
  )
}

// GSM-7 letters fit 160 to an SMS (153 when split); anything else, like Urdu, 70 (67).
const GSM = /^[@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !"#¤%&'()*+,\-./0-9:;<=>?¡A-ZÄÖÑÜ§¿a-zäöñüà^{}\\[~\]|€]*$/

function segments(text: string) {
  const gsm = GSM.test(text)
  const n = [...text].length
  const one = gsm ? 160 : 70
  const part = gsm ? 153 : 67
  return { n, parts: n <= one ? 1 : Math.ceil(n / part), gsm }
}

/** The message as WhatsApp shows it, from the sample values, against WhatsApp's length limit. */
function WhatsappPreview({ c, lang, vars }: { c: TemplateContent; lang: string; vars: Record<string, string> }) {
  const ur = lang === 'ur'
  const text = fill(c.text, vars)
  const n = [...text].length
  return (
    <div className="flex flex-col gap-1.5">
      <div
        lang={ur ? 'ur' : undefined}
        dir={ur ? 'rtl' : undefined}
        className={cn(
          'max-w-[92%] self-start rounded-[4px_14px_14px_14px] border border-success-border bg-success-bg px-3 py-2 text-[14px] break-words whitespace-pre-wrap text-heading',
          ur ? 'font-urdu leading-[2.1]' : '',
        )}
      >
        {text || '(empty)'}
      </div>
      <span className={cn('text-[13px]', n > WHATSAPP_MAX ? 'text-destructive' : 'text-muted-foreground')}>
        {n.toLocaleString('en-US')} of {WHATSAPP_MAX.toLocaleString('en-US')} characters
        {n > WHATSAPP_MAX ? ': too long for one WhatsApp message' : ''}
      </span>
    </div>
  )
}

/** The message as an SMS, from the sample values, with how many parts it takes. */
function SmsPreview({ c, lang, vars }: { c: TemplateContent; lang: string; vars: Record<string, string> }) {
  const ur = lang === 'ur'
  const text = fill(c.text, vars)
  const s = segments(text)
  return (
    <div className="flex flex-col gap-1.5">
      <div
        lang={ur ? 'ur' : undefined}
        dir={ur ? 'rtl' : undefined}
        className={cn(
          'max-w-[92%] self-start bg-muted px-3 py-2 text-[14px] break-words whitespace-pre-wrap text-heading',
          ur ? 'rounded-[14px_14px_14px_4px] font-urdu leading-[2.1]' : 'rounded-[14px_14px_14px_4px]',
        )}
      >
        {text || '(empty)'}
      </div>
      <span className="text-[13px] text-muted-foreground">
        {s.n} characters · {s.parts} SMS{s.parts === 1 ? '' : ' parts'}
        {s.gsm ? '' : ' (Unicode: 70 to an SMS)'}
      </span>
    </div>
  )
}

function LanguageEditor({
  code,
  label,
  c,
  onChange,
  onRemove,
  vars,
  canRemove,
  channel,
}: {
  code: string
  label: string
  c: TemplateContent
  onChange: (c: TemplateContent) => void
  onRemove: () => void
  vars: Record<string, string>
  canRemove: boolean
  channel: Channel
}) {
  const email = channel === 'email'
  const pushed = channel === 'push'
  const ur = code === 'ur'
  const [html, setHtml] = useState(!!c.html)
  const rtl = ur ? { lang: 'ur', dir: 'rtl' as const } : {}
  const urduText = ur ? 'font-urdu text-[15px] leading-[2.1]' : ''
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-center justify-between gap-2">
        <span className="font-medium text-heading">
          {label}{' '}
          {ur ? (
            <span lang="ur" className="font-urdu font-normal">
              اردو
            </span>
          ) : null}
        </span>
        {canRemove ? (
          <Button variant="ghost" size="sm" onClick={onRemove}>
            Remove {label}
          </Button>
        ) : null}
      </div>
      {email || pushed ? (
        <Field label={pushed ? 'Title' : 'Subject'} htmlFor={`tpl-${code}-subject`}>
          <Input
            id={`tpl-${code}-subject`}
            {...rtl}
            value={c.subject ?? ''}
            onChange={(e) => onChange({ ...c, subject: e.target.value })}
            className={urduText}
          />
        </Field>
      ) : null}
      <Field label="Text" htmlFor={`tpl-${code}-text`}>
        <Textarea
          id={`tpl-${code}-text`}
          {...rtl}
          rows={5}
          value={c.text}
          onChange={(e) => onChange({ ...c, text: e.target.value })}
          className={cn('font-sans text-[14px]', urduText)}
        />
      </Field>
      {!email ? null : html ? (
        <Field label="HTML version" htmlFor={`tpl-${code}-html`} hint="Variables are HTML-escaped here.">
          <Textarea
            id={`tpl-${code}-html`}
            rows={4}
            value={c.html ?? ''}
            onChange={(e) => onChange({ ...c, html: e.target.value || null })}
          />
        </Field>
      ) : (
        <button
          type="button"
          onClick={() => setHtml(true)}
          className="cursor-pointer self-start border-0 bg-transparent p-0 text-[14px] font-medium text-brand hover:text-primary-hover"
        >
          Add an HTML version
        </button>
      )}
      {email ? (
        <EmailPreview c={c} lang={code} vars={vars} />
      ) : pushed ? (
        <PushPreview c={c} lang={code} vars={vars} />
      ) : channel === 'whatsapp' ? (
        <WhatsappPreview c={c} lang={code} vars={vars} />
      ) : (
        <SmsPreview c={c} lang={code} vars={vars} />
      )}
    </div>
  )
}

function VariablesEditor({
  value,
  onChange,
  detected,
}: {
  value: TemplateVariable[]
  onChange: (v: TemplateVariable[]) => void
  detected: string[]
}) {
  const missing = detected.filter((n) => !value.some((v) => v.name === n))
  const set = (i: number, patch: Partial<TemplateVariable>) =>
    onChange(value.map((v, j) => (j === i ? { ...v, ...patch } : v)))
  return (
    <div className="flex flex-col gap-2">
      <h3 className="m-0 text-[14px] font-medium">Variables</h3>
      {value.length ? (
        <div className="flex flex-col gap-2">
          {value.map((v, i) => (
            <div key={i} className="grid grid-cols-[repeat(auto-fit,minmax(140px,1fr))] items-end gap-2 rounded-lg border border-divider p-2.5 sm:border-0 sm:p-0">
              <Field label={i === 0 ? 'Name' : ''} htmlFor={`var-${i}-name`}>
                <Input
                  id={`var-${i}-name`}
                  aria-label="Variable name"
                  value={v.name}
                  onChange={(e) => set(i, { name: e.target.value.trim() })}
                  className="font-mono"
                />
              </Field>
              <Field label={i === 0 ? 'Sample' : ''} htmlFor={`var-${i}-sample`}>
                <Input
                  id={`var-${i}-sample`}
                  aria-label="Sample value"
                  value={v.sample}
                  onChange={(e) => set(i, { sample: e.target.value })}
                />
              </Field>
              <div className="flex min-h-10 items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <Checkbox
                    id={`var-${i}-required`}
                    checked={v.required}
                    onCheckedChange={(on) => set(i, { required: on === true })}
                  />
                  <label htmlFor={`var-${i}-required`} className="cursor-pointer text-[14px]">
                    Required
                  </label>
                </div>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={`Remove ${v.name || 'variable'}`}
                  onClick={() => onChange(value.filter((_, j) => j !== i))}
                >
                  <XIcon className="size-4" />
                </Button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <p className="m-0 text-[14px] text-subtle">No variables. Mark them in the text as {'{{name}}'}.</p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          variant="secondary"
          size="sm"
          onClick={() => onChange([...value, { name: '', required: true, sample: '' }])}
        >
          <PlusIcon className="size-4" />
          Add variable
        </Button>
        {missing.length ? (
          <span className="text-[14px] text-warning">
            Used in the text but not listed: <span className="font-mono">{missing.join(', ')}</span>{' '}
            <button
              type="button"
              onClick={() => onChange([...value, ...missing.map((name) => ({ name, required: true, sample: '' }))])}
              className="cursor-pointer border-0 bg-transparent p-0 font-medium text-brand hover:text-primary-hover"
            >
              Add them
            </button>
          </span>
        ) : null}
      </div>
    </div>
  )
}

function TestDialog({ t, open, onOpenChange }: { t: MessageTemplate; open: boolean; onOpenChange: (o: boolean) => void }) {
  const test = useTestTemplate()
  const [to, setTo] = useState('')
  const langs = Object.keys(t.content)
  const [lang, setLang] = useState(langs[0] ?? 'en')
  const [sent, setSent] = useState(false)
  const r = recipient(t.channel)
  const valid = r.ok(to)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[480px]">
        <DialogHeader>
          <DialogTitle>Send a test of {t.name}</DialogTitle>
          <DialogDescription>Uses each variable&apos;s sample value. It shows in the message log.</DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-4"
          noValidate
          onSubmit={async (e) => {
            e.preventDefault()
            if (!valid) return
            setSent(false)
            const ok = await test.mutateAsync({ slug: t.project, name: t.name, to, lang }).then(() => true).catch(() => false)
            setSent(ok)
          }}
        >
          <Field label="To" htmlFor="tpl-test-to">
            <Input id="tpl-test-to" value={to} onChange={(e) => setTo(e.target.value.trim())} placeholder={r.placeholder} />
          </Field>
          {langs.length > 1 ? (
            <Field label="Language" htmlFor="tpl-test-lang">
              <Select
                id="tpl-test-lang"
                value={lang}
                onValueChange={setLang}
                options={langs.map((l) => ({ value: l, label: l === 'ur' ? 'Urdu' : 'English' }))}
              />
            </Field>
          ) : null}
          {test.error ? <Alert tone="danger">{errorMessage(test.error)}</Alert> : null}
          {sent ? <Alert tone="info">Queued. Check the message log for its progress.</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>Close</Button>
            <Button type="submit" disabled={!valid || test.isPending}>{test.isPending ? 'Sending…' : 'Send test'}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function TemplateEditor({
  t,
  onDirtyChange,
}: {
  t: MessageTemplate
  onDirtyChange: (dirty: boolean) => void
}) {
  const put = usePutTemplate()
  const remove = useDeleteTemplate()
  const scoped = useProjectSlug()
  // The version the draft started from: a save by someone else doesn't throw the draft away.
  const [base, setBase] = useState<MessageTemplate>(t)
  const [draft, setDraft] = useState<Draft>(() => draftOf(t))
  const [testing, setTesting] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const changed = JSON.stringify(draft) !== JSON.stringify(draftOf(base))
  const newer = t.version !== base.version
  useEffect(() => {
    // Nothing edited: follow the newest version quietly.
    if (newer && !changed) {
      setBase(t)
      setDraft(draftOf(t))
    }
  }, [newer, changed, t])
  useEffect(() => onDirtyChange(changed), [changed, onDirtyChange])
  useUnsavedChanges(changed, 'Template edits')
  const vars = samples(draft.variables)
  const detected = markers(...Object.values(draft.content).flatMap((c) => [c.subject, c.text, c.html]))
  const langs = LANGS.filter((l) => draft.content[l.code])
  const missingLangs = LANGS.filter((l) => !draft.content[l.code])
  const setContent = (code: string, c: TemplateContent | null) => {
    const content = { ...draft.content }
    if (c) content[code] = c
    else delete content[code]
    setDraft({ ...draft, content })
  }
  const example = {
    channel: t.channel,
    to: t.channel === 'email' ? 'crew@example.com' : recipient(t.channel).placeholder,
    template: t.name,
    ...(langs.length > 1 ? { lang: 'ur' } : {}),
    vars,
  }

  return (
    <section
      aria-labelledby="mt-title"
      className="flex min-w-0 flex-[999_1_640px] flex-col gap-4 rounded-xl border border-border bg-card px-5 py-[18px]"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 id="mt-title" className="m-0 font-mono text-lg font-medium break-all">
            {t.name}
          </h2>
          <div className="text-[14px] text-muted-foreground">
            {scoped ? channelName(t.channel) : `${t.project} · ${channelName(t.channel).toLowerCase()}`} · sent {t.sent_today} today · v{t.version}, edited {formatDate(t.updated_at)} by {t.updated_by}
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="secondary"
            onClick={() => setTesting(true)}
            disabled={changed}
            aria-describedby={changed ? 'mt-test-why' : undefined}
          >
            Send test
          </Button>
          <Button
            disabled={!changed || put.isPending}
            onClick={() => {
              const sent = draft
              put.mutate(
                { slug: t.project, name: t.name, body: sent },
                {
                  // What the server keeps may differ in shape from the draft (defaults filled
                  // in): the draft follows it, or the template would stay "changed". Edits
                  // typed while it saved are kept, still to save.
                  onSuccess: (saved) => {
                    setBase(saved as MessageTemplate)
                    setDraft((now) =>
                      JSON.stringify(now) === JSON.stringify(sent) ? draftOf(saved as MessageTemplate) : now,
                    )
                  },
                },
              )
            }}
          >
            {put.isPending ? 'Saving…' : `Save as v${t.version + 1}`}
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" aria-label="Template actions">
                <EllipsisIcon className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              {changed ? (
                <DropdownMenuItem
                  onSelect={() => {
                    setBase(t)
                    setDraft(draftOf(t))
                  }}
                >
                  Discard changes
                </DropdownMenuItem>
              ) : null}
              <DropdownMenuItem tone="danger" onSelect={() => setDeleting(true)}>
                Delete template
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      {changed ? (
        <p id="mt-test-why" className="-mt-2 m-0 text-right text-[14px] text-muted-foreground">
          Save first: a test sends the saved version.
        </p>
      ) : null}
      {newer && changed ? (
        <Alert tone="warning">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="m-0">
              <strong>v{t.version} was saved by {t.updated_by}</strong> while you edited v{base.version}. Saving
              yours replaces it.
            </p>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => {
                setBase(t)
                setDraft(draftOf(t))
              }}
            >
              Load v{t.version}
            </Button>
          </div>
        </Alert>
      ) : null}

      <Field label="Description" htmlFor="tpl-desc">
        <Input
          id="tpl-desc"
          value={draft.description}
          onChange={(e) => setDraft({ ...draft, description: e.target.value })}
          placeholder="What this message is for"
        />
      </Field>

      <div className="grid grid-cols-[repeat(auto-fit,minmax(280px,1fr))] gap-4">
        {langs.map((l) => (
          <LanguageEditor
            key={l.code}
            code={l.code}
            label={l.label}
            c={draft.content[l.code]}
            onChange={(c) => setContent(l.code, c)}
            onRemove={() => setContent(l.code, null)}
            canRemove={langs.length > 1}
            channel={t.channel}
            vars={vars}
          />
        ))}
      </div>
      {missingLangs.length ? (
        <div>
          {missingLangs.map((l) => (
            <Button
              key={l.code}
              variant="secondary"
              size="sm"
              onClick={() => setContent(l.code, t.channel === 'email' ? { subject: '', text: '' } : { text: '' })}
            >
              <PlusIcon className="size-4" />
              Add {l.label} version
            </Button>
          ))}
        </div>
      ) : null}

      <VariablesEditor
        value={draft.variables}
        onChange={(variables) => setDraft({ ...draft, variables })}
        detected={detected}
      />

      {put.error ? <Alert tone="danger">{errorMessage(put.error)}</Alert> : null}

      <code className="rounded-lg bg-navy px-3.5 py-3 font-mono text-[12px] break-all whitespace-pre-wrap text-[#E4E8E4]">
        {`POST /v1/projects/${t.project}/messages  ${JSON.stringify(example)}`}
      </code>

      <TestDialog key={`${t.id}-test`} t={t} open={testing} onOpenChange={setTesting} />
      <ConfirmDialog
        open={deleting}
        onOpenChange={setDeleting}
        title={`Delete ${t.name}?`}
        description={<>Products sending with this template get an error until it exists again. Sent messages stay in the log.</>}
        confirmLabel="Delete template"
        onConfirm={() => remove.mutateAsync({ slug: t.project, name: t.name })}
      />
    </section>
  )
}

function NewTemplateDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean
  onOpenChange: (o: boolean) => void
  onCreated: (name: string) => void
}) {
  const projects = useProjects()
  const put = usePutTemplate()
  // On a project's page the template is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [channel, setChannel] = useState<Channel>('email')
  const [name, setName] = useState('')
  const [subject, setSubject] = useState('')
  const [text, setText] = useState('')
  const nameOk = /^[a-z0-9][a-z0-9_]{0,63}$/.test(name)
  // SMS and WhatsApp are text alone.
  const textOnly = channel === 'sms' || channel === 'whatsapp'
  const tooLong = channel === 'whatsapp' && [...text].length > WHATSAPP_MAX
  const ready = project && nameOk && (channel !== 'email' || subject.trim()) && text.trim() && !tooLong

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!ready) return
    const t = await put
      .mutateAsync({
        slug: project,
        name,
        body: {
          channel,
          description: '',
          content: { en: textOnly || !subject.trim() ? { text } : { subject, text } },
          variables: markers(textOnly ? '' : subject, text).map((n) => ({ name: n, required: true, sample: '' })),
        },
      })
      .catch(() => null)
    if (t) {
      onOpenChange(false)
      onCreated(t.name)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>New template</DialogTitle>
          <DialogDescription>
            Start with English; add Urdu (and for email, an HTML version) and sample values next.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3">
            {scoped ? null : (
              <Field label="Project" htmlFor="nt-project">
                <Select
                  id="nt-project"
                  value={project}
                  onValueChange={setProject}
                  placeholder="Choose…"
                  options={(projects.data ?? []).map((p) => ({ value: p.slug, label: `${p.slug} · ${p.name}` }))}
                />
              </Field>
            )}
            <Field label="Name" htmlFor="nt-name" error={name && !nameOk ? 'Lowercase letters, digits and _' : null}>
              <Input id="nt-name" value={name} onChange={(e) => setName(e.target.value.trim())} placeholder="sl_fault_alert" className="font-mono" />
            </Field>
          </div>
          <Field label="Channel" htmlFor="nt-channel">
            <Select
              id="nt-channel"
              value={channel}
              onValueChange={(v) => setChannel(v as Channel)}
              options={[
                { value: 'email', label: 'Email' },
                { value: 'sms', label: 'SMS' },
                { value: 'whatsapp', label: 'WhatsApp' },
                { value: 'push', label: 'Push notification' },
              ]}
            />
          </Field>
          {!textOnly ? (
            <Field label={channel === 'push' ? 'Title' : 'Subject'} htmlFor="nt-subject">
              <Input id="nt-subject" value={subject} onChange={(e) => setSubject(e.target.value)} placeholder="Fault at {{device}}" />
            </Field>
          ) : null}
          <Field
            label="Text"
            htmlFor="nt-text"
            error={tooLong ? `Up to ${WHATSAPP_MAX.toLocaleString('en-US')} characters for WhatsApp` : null}
            hint={
              channel === 'whatsapp'
                ? 'Text only, up to 4,096 characters. Mark variables as {{name}} or {{1}}, {{2}}; they’re listed for you.'
                : 'Mark variables as {{name}}; they’re listed for you.'
            }
          >
            <Textarea
              id="nt-text"
              rows={5}
              value={text}
              onChange={(e) => setText(e.target.value)}
              className="font-sans text-[14px]"
              placeholder="Switch {{switch}} at {{device}} is not responding."
            />
          </Field>
          {put.error ? <Alert tone="danger">{errorMessage(put.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
            <Button type="submit" disabled={!ready || put.isPending}>{put.isPending ? 'Creating…' : 'Create template'}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

const CHANNEL_ICONS: Record<Channel, React.ComponentType<{ className?: string }>> = {
  email: MailIcon,
  sms: SmartphoneIcon,
  whatsapp: MessageCircleIcon,
  push: BellIcon,
}

function firstLine(t: MessageTemplate) {
  const c = t.content.en ?? Object.values(t.content)[0]
  return t.description || c?.subject || c?.text.split('\n').find((l) => l.trim()) || ''
}

/** Messages › Templates: every template in one table; a row opens the template's own page. */
export function TemplatesTab() {
  const scoped = useProjectSlug()
  const slug = scoped ?? ''
  const templates = useTemplates(scoped)
  const navigate = useNavigate()
  const [query, setQuery] = useState('')
  const [channel, setChannel] = useState<'all' | Channel>('all')
  const [creating, setCreating] = useState(false)
  const [createKey, setCreateKey] = useState(0)
  const all = (templates.data ?? []).filter((t) => !scoped || t.project === scoped)
  const channels = (['email', 'sms', 'whatsapp', 'push'] as Channel[]).filter((c) => all.some((t) => t.channel === c))
  const q = query.trim().toLowerCase()
  const list = all.filter((t) => (channel === 'all' || t.channel === channel) && (!q || t.name.includes(q) || firstLine(t).toLowerCase().includes(q)))
  const openCreate = () => {
    setCreateKey((k) => k + 1)
    setCreating(true)
  }
  const example = all.find((t) => t.channel === 'sms') ?? all[0]
  const ctor = example?.channel === 'email' ? 'email(&to)' : example?.channel === 'push' ? 'push(&user)' : example?.channel === 'whatsapp' ? 'whatsapp(&phone)' : 'sms(&phone)'

  return (
    <div className="flex flex-col gap-6">
      <MessagingHeader
        title="Templates"
        description={
          <>
            Reusable emails, texts and pushes. Your backend sends one with <code className="font-mono text-[13px]">cx.notify</code>; rules and jobs send them too.
          </>
        }
        actions={
          <Button onClick={openCreate}>
            <PlusIcon className="size-4" />
            New template
          </Button>
        }
      />
      {templates.error ? <Alert tone="danger">{errorMessage(templates.error)}</Alert> : null}
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {templates.isSuccess && all.length === 0 ? (
            <Card className="flex flex-col items-start gap-3 px-6 py-8">
              <h2 className="m-0 text-base font-medium">No templates yet</h2>
              <p className="m-0 max-w-[560px] text-subtle">
                A template keeps a message&apos;s wording in Floor, in English and Urdu, so your backend only sends its name and the values.
              </p>
              <Button onClick={openCreate}>
                <PlusIcon className="size-4" />
                New template
              </Button>
            </Card>
          ) : all.length ? (
            <Card className="gap-0 overflow-hidden p-0">
              <div className="flex flex-wrap items-center gap-3 border-b border-divider px-5 py-3">
                <div className="relative min-w-[200px] flex-1">
                  <SearchIcon className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden="true" />
                  <Input aria-label="Find a template" className="pl-9" placeholder="Find a template" value={query} onChange={(e) => setQuery(e.target.value)} />
                </div>
                {channels.length > 1 ? (
                  <ToggleGroup
                    type="single"
                    variant="segment"
                    size="sm"
                    value={channel}
                    onValueChange={(v) => v && setChannel(v as 'all' | Channel)}
                    aria-label="Channel"
                  >
                    <ToggleGroupItem value="all">All</ToggleGroupItem>
                    {channels.map((c) => (
                      <ToggleGroupItem key={c} value={c}>
                        {channelName(c)}
                      </ToggleGroupItem>
                    ))}
                  </ToggleGroup>
                ) : null}
                <span className="text-[13px] text-faint tabular-nums">
                  {list.length} {list.length === 1 ? 'template' : 'templates'}
                </span>
              </div>
              <div className="overflow-x-auto">
                <table className="w-full border-collapse text-[14px]">
                  <thead>
                    <tr className="border-b border-divider text-left text-[12.5px] text-muted-foreground">
                      <th className="w-[44%] px-5 py-2.5 font-normal">Template</th>
                      <th className="px-3 py-2.5 font-normal">Channel</th>
                      <th className="px-3 py-2.5 font-normal">Languages</th>
                      <th className="px-3 py-2.5 text-right font-normal">Sent today</th>
                      <th className="px-5 py-2.5 text-right font-normal">Changed</th>
                    </tr>
                  </thead>
                  <tbody>
                    {list.map((t) => {
                      const Icon = CHANNEL_ICONS[t.channel]
                      return (
                        <tr
                          key={t.id}
                          className="cursor-pointer border-divider hover:bg-active [&:not(:last-child)]:border-b"
                          onClick={() => navigate(paths.template(slug, t.name))}
                        >
                          <td className="max-w-0 px-5 py-3">
                            <Link to={paths.template(slug, t.name)} className="block font-mono text-[13.5px] text-heading no-underline" onClick={(e) => e.stopPropagation()}>
                              {t.name}
                            </Link>
                            <span className="block truncate text-[13px] text-muted-foreground">{firstLine(t)}</span>
                          </td>
                          <td className="px-3 py-3 whitespace-nowrap">
                            <span className="flex items-center gap-2 text-ink">
                              <Icon className="size-4 text-muted-foreground" aria-hidden="true" />
                              {channelName(t.channel)}
                            </span>
                          </td>
                          <td className="px-3 py-3 whitespace-nowrap text-ink">
                            {Object.keys(t.content).map((l, i) => (
                              <span key={l}>
                                {i ? ', ' : ''}
                                {l === 'ur' ? (
                                  <span lang="ur" className="font-urdu">
                                    اردو
                                  </span>
                                ) : l === 'en' ? (
                                  'English'
                                ) : (
                                  l
                                )}
                              </span>
                            ))}
                          </td>
                          <td className="px-3 py-3 text-right text-ink tabular-nums">{t.sent_today.toLocaleString()}</td>
                          <td className="px-5 py-3 text-right whitespace-nowrap text-muted-foreground tabular-nums">
                            v{t.version} · {formatAgo(t.updated_at)}
                          </td>
                        </tr>
                      )
                    })}
                    {list.length === 0 ? (
                      <tr>
                        <td colSpan={5} className="px-5 py-4 text-[13.5px] text-subtle">
                          No template matches.
                        </td>
                      </tr>
                    ) : null}
                  </tbody>
                </table>
              </div>
            </Card>
          ) : null}
        </div>
        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Send one from your backend</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`cx.notify(
  Notification::${ctor}
    .template("${example?.name ?? 'sl_fault_alert'}")
    .var("device", &id)
    .lang("ur"),
).await?;`}
            </pre>
            <span className="text-[13px] text-faint">Floor queues it, retries, and falls back to the backup provider.</span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Languages</h3>
            <span className="text-[13.5px] text-muted-foreground">Floor picks the person&apos;s language when the template has it, and English when not.</span>
          </section>
        </aside>
      </div>
      <NewTemplateDialog
        key={createKey}
        open={creating}
        onOpenChange={setCreating}
        onCreated={(name) => navigate(paths.template(slug, name))}
      />
    </div>
  )
}

/** Messages › Templates › one template: its editor, on its own page. */
export function TemplatePage() {
  const scoped = useProjectSlug()
  const slug = scoped ?? ''
  const { name = '' } = useParams()
  const templates = useTemplates(scoped)
  usePaneCrumb(name)
  const t = (templates.data ?? []).find((x) => x.project === slug && x.name === name)
  return (
    <div className="flex flex-col gap-4">
      <Link to={paths.templates(slug)} className="flex items-center gap-1.5 self-start text-[13.5px] text-muted-foreground no-underline hover:text-ink">
        <ArrowLeftIcon className="size-4" aria-hidden="true" />
        Templates
      </Link>
      {templates.error ? <Alert tone="danger">{errorMessage(templates.error)}</Alert> : null}
      {templates.isSuccess && !t ? <p className="m-0 text-muted-foreground">There&apos;s no template called {name}.</p> : null}
      {t ? <TemplateEditor key={t.id} t={t} onDirtyChange={() => undefined} /> : null}
    </div>
  )
}
