import type * as React from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent } from '@/components/ui/card'
import { Label } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMessaging } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

import { methodsOn, useSettingsDraft } from './draft'

function Method({
  id,
  title,
  description,
  on,
  onChange,
  children,
}: {
  id: string
  title: string
  description: string
  on: boolean
  onChange: (on: boolean) => void
  children?: React.ReactNode
}) {
  return (
    <Card aria-labelledby={`${id}-title`}>
      <CardContent className="flex flex-col gap-4">
        <div className="flex items-start gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <h2 id={`${id}-title`} className="m-0 text-[17px] font-medium text-heading">
              {title}
            </h2>
            <p className="m-0 text-[15px] text-subtle">{description}</p>
          </div>
          <Switch checked={on} onCheckedChange={onChange} aria-labelledby={`${id}-title`} />
        </div>
        {on && children ? <div className="flex flex-wrap gap-4 border-t border-divider pt-4">{children}</div> : null}
      </CardContent>
    </Card>
  )
}

/** Pills for one choice of a few. */
function Pills<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string
  value: T
  options: { value: T; label: string; disabled?: string }[]
  onChange: (v: T) => void
}) {
  return (
    <div role="radiogroup" aria-label={label} className="flex flex-wrap items-center gap-2">
      <span className="mr-1 text-[14px] font-medium text-heading">{label}</span>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          disabled={!!o.disabled}
          title={o.disabled}
          onClick={() => onChange(o.value)}
          className={cn(
            'h-[34px] cursor-pointer rounded-full border px-3.5 text-[14px] disabled:cursor-not-allowed disabled:opacity-60',
            value === o.value
              ? 'border-accent-border bg-accent font-medium text-accent-foreground'
              : 'border-input bg-white font-medium text-foreground hover:bg-muted',
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  )
}

function Group({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-3">
      <span className="text-[13px] font-medium tracking-[0.06em] text-muted-foreground uppercase">{title}</span>
      {children}
    </div>
  )
}

/** Auth › Sign-in methods: each is off until the product turns it on. */
export function AuthMethods() {
  const { project, loading } = useScopedProject()
  const d = useSettingsDraft(project?.slug ?? '')
  const messaging = useMessaging(project?.slug ?? '')
  const sms = messaging.data?.providers.some((p) => p.channel === 'sms' && p.role !== 'off')
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  const s = d.current
  if (d.saved.error) return <p className="text-destructive">{errorMessage(d.saved.error)}</p>
  if (!s) return <p className="text-muted-foreground">Loading…</p>
  const m = s.methods
  const on = methodsOn(s)

  return (
    <>
      <PageHeader
        title="Sign-in methods"
        description={`How ${project.name}'s users sign in. Turn on what the product wants: its own pages show only these, and Floor refuses the rest.`}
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

      <Group title="With a password">
        <Method
          id="am-email-password"
          title="Email and password"
          description='An email address and a password. "Forgot password" sends a reset email.'
          on={m.email_password.on}
          onChange={(v) => d.change((x) => ((x.methods.email_password.on = v), x))}
        >
          <div className="flex min-w-[220px] flex-col gap-1.5">
            <Label htmlFor="am-confirm">Confirm the email first</Label>
            <Select
              id="am-confirm"
              value={m.email_password.confirm_email ? 'yes' : 'no'}
              onValueChange={(v) => d.change((x) => ((x.methods.email_password.confirm_email = v === 'yes'), x))}
              options={[
                { value: 'yes', label: 'Yes, with a link' },
                { value: 'no', label: 'No' },
              ]}
            />
          </div>
          <div className="flex min-w-[220px] flex-col gap-1.5">
            <Label htmlFor="am-min">Shortest password</Label>
            <Select
              id="am-min"
              value={String(m.email_password.min_length)}
              onValueChange={(v) => d.change((x) => ((x.methods.email_password.min_length = Number(v)), x))}
              options={[8, 10, 12, 16].map((n) => ({ value: String(n), label: `${n} characters` }))}
            />
          </div>
        </Method>
        <Method
          id="am-username"
          title="Username and password"
          description="A name unique in the project, with no email needed. Good for people who share a device, like a shop's tablet; the password is reset from the console."
          on={m.username_password.on}
          onChange={(v) => d.change((x) => ((x.methods.username_password.on = v), x))}
        />
      </Group>

      <Group title="With a one-time code">
        <Method
          id="am-email-code"
          title="Email code"
          description="A 6-digit code, or a link to tap, sent to their email. No password to remember."
          on={m.email_code.on}
          onChange={(v) => d.change((x) => ((x.methods.email_code.on = v), x))}
        >
          <Pills
            label="Send"
            value={m.email_code.send}
            onChange={(v) => d.change((x) => ((x.methods.email_code.send = v), x))}
            options={[
              { value: 'code', label: 'A code' },
              { value: 'link', label: 'A link' },
              { value: 'both', label: 'Both' },
            ]}
          />
          <span className="ml-auto self-center text-[14px] text-subtle">Codes last 10 minutes; 5 tries</span>
        </Method>
        <Method
          id="am-phone-code"
          title="Phone code"
          description="A 6-digit code to their phone number."
          on={m.phone_code.on}
          onChange={(v) => d.change((x) => ((x.methods.phone_code.on = v), x))}
        >
          {messaging.data && !sms ? (
            <p className="m-0 text-[14px] text-warning-ink">
              Codes go by SMS, and this project has no SMS provider yet.{' '}
              <Link to={paths.providers(project.slug)} className="font-medium">
                Add one in Providers
              </Link>{' '}
              before saving.
            </p>
          ) : (
            <span className="text-[14px] text-subtle">
              By SMS, through the project&apos;s{' '}
              <Link to={paths.providers(project.slug)} className="font-medium">
                SMS provider
              </Link>
              . Codes last 10 minutes; 5 tries.
            </span>
          )}
        </Method>
      </Group>

      <Group title="With another account">
        <Card>
          <CardContent className="flex flex-col divide-y divide-divider p-0">
            {['Google', 'Microsoft', 'Apple', 'Any OpenID Connect provider'].map((p) => (
              <div key={p} className="flex items-center gap-3 px-5 py-4">
                <span className="flex-1 text-[15px] font-medium text-heading">{p}</span>
                <Badge tone="neutral">Coming later</Badge>
              </div>
            ))}
          </CardContent>
        </Card>
      </Group>

      <p className="m-0 rounded-lg border border-info-bg bg-info-bg px-4 py-3 text-[15px] text-info">
        <strong>On for {project.name}: {on.length ? on.join(', ') : 'nothing yet'}.</strong> Turning a method off ends no
        one&apos;s session; they choose another method the next time they sign in.
      </p>
    </>
  )
}
