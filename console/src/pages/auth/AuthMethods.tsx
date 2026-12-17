import { AtSignIcon, MailCheckIcon, MailIcon, SmartphoneIcon } from 'lucide-react'
import type * as React from 'react'
import { Link } from 'react-router'

import { SignInLogo, type SignInBrand } from '@/components/brand/SignInLogos'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProviderLogo } from '@/components/messaging/ProviderLogo'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage, type MessageProvider } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMessaging } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

import { methodsOn, useSettingsDraft } from './draft'

/** One method: an icon chip, its words, a switch, and its options under it while it is on. */
function Method({
  id,
  icon,
  title,
  description,
  on,
  onChange,
  children,
}: {
  id: string
  icon: React.ReactNode
  title: string
  description: React.ReactNode
  on: boolean
  onChange?: (on: boolean) => void
  children?: React.ReactNode
}) {
  return (
    <div className="flex items-start gap-4 border-divider px-5 py-4 [&:not(:last-child)]:border-b">
      <span className="flex size-9 shrink-0 items-center justify-center rounded-lg border border-border bg-active text-muted-foreground">
        {icon}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-3">
        <div className="flex items-start gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <h3 id={`${id}-title`} className={cn('m-0 text-[14.5px] font-medium', on || onChange ? 'text-heading' : 'text-subtle')}>
              {title}
            </h3>
            <p className="m-0 text-[13.5px] text-muted-foreground">{description}</p>
          </div>
          {onChange ? <Switch checked={on} onCheckedChange={onChange} aria-labelledby={`${id}-title`} /> : <Badge tone="neutral">Coming later</Badge>}
        </div>
        {on && children ? <div className="flex flex-wrap items-center gap-x-6 gap-y-3 text-[13.5px]">{children}</div> : null}
      </div>
    </div>
  )
}

function Panel({ title, note, children }: { title: string; note?: string; children: React.ReactNode }) {
  return (
    <Card className="gap-0 overflow-hidden p-0">
      <div className="flex flex-col gap-0.5 border-b border-divider px-5 py-3.5">
        <h2 className="m-0 text-[15px] font-medium text-heading">{title}</h2>
        {note ? <span className="text-[13px] text-muted-foreground">{note}</span> : null}
      </div>
      {children}
    </Card>
  )
}

/** A label beside its control, in one row. */
function Inline({ label, htmlFor, children }: { label: string; htmlFor?: string; children: React.ReactNode }) {
  return (
    <div className="flex items-center gap-2.5">
      <label htmlFor={htmlFor} className="text-muted-foreground">
        {label}
      </label>
      {children}
    </div>
  )
}

/** A segmented choice of a few. */
function Segments<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: { value: T; label: string }[]; onChange: (v: T) => void }) {
  return (
    <div className="flex items-center gap-2.5">
      <span className="text-muted-foreground">{label}</span>
      <div role="radiogroup" aria-label={label} className="flex rounded-full border border-border p-0.5">
        {options.map((o) => (
          <button
            key={o.value}
            type="button"
            role="radio"
            aria-checked={value === o.value}
            onClick={() => onChange(o.value)}
            className={cn(
              'h-7 cursor-pointer rounded-full border-0 px-3 text-[13px]',
              value === o.value ? 'bg-active font-medium text-heading' : 'bg-transparent text-muted-foreground hover:text-ink',
            )}
          >
            {o.label}
          </button>
        ))}
      </div>
    </div>
  )
}

const SOCIAL: { brand: SignInBrand; title: string; description: string }[] = [
  { brand: 'google', title: 'Google', description: 'Any Google account, including Google Workspace.' },
  { brand: 'microsoft', title: 'Microsoft', description: 'Work and school accounts from Microsoft Entra ID, and personal ones.' },
  { brand: 'apple', title: 'Apple', description: 'Sign in with Apple. People can hide their real email behind an Apple relay address.' },
  { brand: 'openid', title: 'Any OpenID Connect provider', description: 'Okta, Auth0, Keycloak or your own, by its issuer URL.' },
]

/** The sign-in card the product's pages show, drawn from what is on. */
function Preview({ name, short, m }: { name: string; short: string; m: ReturnType<typeof useSettingsDraft>['current'] & object }) {
  const x = m.methods
  const code = x.email_code.on
  const pw = x.email_password.on || x.username_password.on
  const phone = x.phone_code.on
  const field = x.username_password.on && !x.email_password.on && !code ? 'Username' : x.username_password.on ? 'Email or username' : 'Email'
  const any = code || pw || phone
  const btn = 'flex h-9 items-center justify-center rounded-lg border border-border text-[13.5px] text-ink'
  return (
    <div className="flex flex-col gap-3 rounded-xl border border-border bg-card p-5">
      <span className="flex items-center gap-2 text-[14px] font-medium text-heading">
        <span className="flex size-6 items-center justify-center rounded-md bg-[#ea580c] text-[10px] font-bold text-white">{short}</span>
        {name}
      </span>
      <span className="text-[19px] font-semibold text-heading">Sign in</span>
      {!any ? (
        <span className="text-[13px] text-faint">Nothing is on, so nobody can sign in yet.</span>
      ) : (
        <>
          {code || pw ? (
            <>
              <span className="text-[12.5px] text-muted-foreground">{field}</span>
              <span className="flex h-9 items-center rounded-lg border border-input bg-field px-3 text-[13.5px] text-faint">sara@example.com</span>
              <span className="flex h-9 items-center justify-center rounded-lg bg-primary text-[13.5px] font-medium text-primary-foreground">
                {code ? (x.email_code.send === 'link' ? 'Email me a link' : 'Email me a code') : 'Continue'}
              </span>
            </>
          ) : null}
          {code && pw ? <span className={btn}>Use my password</span> : null}
          {phone ? <span className={btn}>{code || pw ? 'Use my phone' : 'Text me a code'}</span> : null}
        </>
      )}
    </div>
  )
}

function SmsLine({ slug, sms }: { slug: string; sms: MessageProvider[] }) {
  const main = sms.find((p) => p.role === 'main') ?? sms[0]
  const backup = sms.find((p) => p.role === 'backup')
  if (!main) {
    return (
      <span className="text-muted-foreground">
        Codes go by SMS, and this project has no SMS provider yet.{' '}
        <Link to={paths.providers(slug)} className="font-medium text-ink">
          Add one in Providers
        </Link>{' '}
        before saving.
      </span>
    )
  }
  return (
    <span className="flex flex-wrap items-center gap-2 text-muted-foreground">
      Sent with
      <ProviderLogo kind={main.kind} size="sm" />
      <Link to={paths.providers(slug)} className="text-ink">
        {main.name}
      </Link>
      {backup ? (
        <>
          with
          <ProviderLogo kind={backup.kind} size="sm" />
          <span className="text-ink">{backup.name}</span> as backup
        </>
      ) : null}
    </span>
  )
}

/** Auth › Sign-in methods: each is off until the product turns it on. */
export function AuthMethods() {
  const { project, loading } = useScopedProject()
  const d = useSettingsDraft(project?.slug ?? '')
  const messaging = useMessaging(project?.slug ?? '')
  const sms = (messaging.data?.providers ?? []).filter((p) => p.channel === 'sms' && p.role !== 'off')
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  const s = d.current
  if (d.saved.error) return <p className="text-destructive">{errorMessage(d.saved.error)}</p>
  if (!s) return <p className="text-muted-foreground">Loading…</p>
  const m = s.methods
  const on = methodsOn(s)
  const short = project.slug.slice(0, 2).toUpperCase()

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Sign-in methods"
        description={`How people prove who they are. Turn on as many as you like; your app's pages show only these, and Floor refuses the rest.`}
        actions={
          d.dirty ? (
            <>
              <Button variant="secondary" onClick={d.discard}>
                Discard
              </Button>
              <Button onClick={() => void d.save()} disabled={d.put.isPending}>
                {d.put.isPending ? 'Saving…' : 'Save'}
              </Button>
            </>
          ) : null
        }
      />
      {d.put.error ? (
        <p className="m-0 text-destructive" role="alert">
          {errorMessage(d.put.error)}
        </p>
      ) : null}
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <Panel title="With a password">
            <Method
              id="am-email-password"
              icon={<MailIcon className="size-4" aria-hidden="true" />}
              title="Email and password"
              description="An email address and a password. Floor stores only a hash; “Forgot password” sends a reset email."
              on={m.email_password.on}
              onChange={(v) => d.change((x) => ((x.methods.email_password.on = v), x))}
            >
              <Inline label="Confirm the email first" htmlFor="am-confirm">
                <Select
                  id="am-confirm"
                  className="w-[170px]"
                  value={m.email_password.confirm_email ? 'yes' : 'no'}
                  onValueChange={(v) => d.change((x) => ((x.methods.email_password.confirm_email = v === 'yes'), x))}
                  options={[
                    { value: 'yes', label: 'Yes, with a link' },
                    { value: 'no', label: 'No' },
                  ]}
                />
              </Inline>
              <Inline label="Shortest password" htmlFor="am-min">
                <Select
                  id="am-min"
                  className="w-[150px]"
                  value={String(m.email_password.min_length)}
                  onValueChange={(v) => d.change((x) => ((x.methods.email_password.min_length = Number(v)), x))}
                  options={[8, 10, 12, 16].map((n) => ({ value: String(n), label: `${n} characters` }))}
                />
              </Inline>
            </Method>
            <Method
              id="am-username"
              icon={<AtSignIcon className="size-4" aria-hidden="true" />}
              title="Username and password"
              description="For a shared device, like a crew tablet, where nobody has their own email. The password is reset from the console."
              on={m.username_password.on}
              onChange={(v) => d.change((x) => ((x.methods.username_password.on = v), x))}
            />
          </Panel>

          <Panel title="With a one-time code" note="Codes last 10 minutes and allow 5 tries.">
            <Method
              id="am-email-code"
              icon={<MailCheckIcon className="size-4" aria-hidden="true" />}
              title="Email code"
              description="A 6-digit code, or a link to tap, sent to their email. No password to remember."
              on={m.email_code.on}
              onChange={(v) => d.change((x) => ((x.methods.email_code.on = v), x))}
            >
              <Segments
                label="Send"
                value={m.email_code.send}
                onChange={(v) => d.change((x) => ((x.methods.email_code.send = v), x))}
                options={[
                  { value: 'code', label: 'A code' },
                  { value: 'link', label: 'A link' },
                  { value: 'both', label: 'Both' },
                ]}
              />
            </Method>
            <Method
              id="am-phone-code"
              icon={<SmartphoneIcon className="size-4" aria-hidden="true" />}
              title="Phone code"
              description="A 6-digit code to their phone number, sent with your SMS provider."
              on={m.phone_code.on}
              onChange={(v) => d.change((x) => ((x.methods.phone_code.on = v), x))}
            >
              {messaging.data ? <SmsLine slug={project.slug} sms={sms} /> : null}
            </Method>
          </Panel>

          <Panel title="With another account" note="A button that signs people in with an account they already have. Floor doesn't offer these yet.">
            {SOCIAL.map((x) => (
              <Method key={x.brand} id={`am-${x.brand}`} icon={<SignInLogo brand={x.brand} />} title={x.title} description={x.description} on={false} />
            ))}
          </Panel>
        </div>

        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">What people see</h3>
            <Preview name={project.name} short={short} m={s} />
            <span className="text-[13px] text-faint">
              Your app shows this with <code className="font-mono text-[12.5px]">createAuth</code>, or builds its own.
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">On now</h3>
            <span className="text-ink">{on.length ? on.map((x) => x[0].toUpperCase() + x.slice(1)).join(', ') : 'Nothing yet'}</span>
            <span className="text-[13px] text-faint">Turning a method off ends no one&apos;s session; they pick another the next time they sign in.</span>
          </section>
        </aside>
      </div>
    </div>
  )
}
