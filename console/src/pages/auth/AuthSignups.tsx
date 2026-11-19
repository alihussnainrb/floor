import { useState } from 'react'

import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage, type SignupMode } from '@/lib/api'
import { useProjectRoles } from '@/lib/queries'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

import { useSettingsDraft } from './draft'

const MODES: { value: SignupMode; title: string; body: string }[] = [
  { value: 'invite', title: 'Invited people only', body: 'An admin invites them, from Users or from the product with cx.grant.' },
  { value: 'open', title: 'Anyone', body: "A sign-up page or call makes the account; the product gives them a role." },
  { value: 'domains', title: 'Anyone at these domains', body: 'gulbergresidency.pk, for example. Everyone else needs an invite.' },
]

/** Auth › Sign-ups and sessions. */
export function AuthSignups() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const d = useSettingsDraft(slug)
  const roles = useProjectRoles(slug)
  const [domains, setDomains] = useState<string | null>(null)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  if (d.saved.error) return <p className="text-destructive">{errorMessage(d.saved.error)}</p>
  const s = d.current
  if (!s) return <p className="text-muted-foreground">Loading…</p>
  const domainText = domains ?? s.signup_domains.join(', ')

  return (
    <>
      <PageHeader
        title="Sign-ups and sessions"
        description={`Who may make an account in ${project.name}, and how long they stay signed in.`}
        actions={
          d.dirty ? (
            <>
              <Button
                variant="secondary"
                onClick={() => {
                  d.discard()
                  setDomains(null)
                }}
              >
                Discard
              </Button>
              <Button
                onClick={() => void d.save().then(() => setDomains(null))}
                disabled={d.put.isPending}
              >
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

      <Card aria-labelledby="as-who">
        <CardHeader>
          <CardTitle id="as-who">Who can make an account</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div role="radiogroup" aria-labelledby="as-who" className="grid gap-3 sm:grid-cols-3">
            {MODES.map((m) => (
              <button
                key={m.value}
                type="button"
                role="radio"
                aria-checked={s.signup === m.value}
                onClick={() => d.change((x) => ((x.signup = m.value), x))}
                className={cn(
                  'flex cursor-pointer flex-col gap-1 rounded-xl p-4 text-left',
                  s.signup === m.value ? 'border-2 border-primary bg-accent' : 'border border-input bg-white hover:bg-muted',
                )}
              >
                <span className={cn('text-[15px] font-extrabold', s.signup === m.value ? 'text-accent-foreground' : 'text-heading')}>
                  {m.title}
                </span>
                <span className="text-[13px] text-subtle">{m.body}</span>
              </button>
            ))}
          </div>
          {s.signup === 'domains' ? (
            <Field label="Domains" htmlFor="as-domains" hint="Separated by commas.">
              <Input
                id="as-domains"
                value={domainText}
                placeholder="gulbergresidency.pk"
                onChange={(e) => {
                  setDomains(e.target.value)
                  const list = e.target.value.split(',').map((x) => x.trim()).filter(Boolean)
                  d.change((x) => ((x.signup_domains = list), x))
                }}
              />
            </Field>
          ) : null}
          <div className="flex flex-wrap gap-6 border-t border-divider pt-4">
            <div className="flex min-w-[260px] flex-col gap-1.5">
              <label htmlFor="as-role" className="font-semibold text-heading">
                A new account&apos;s role
              </label>
              <Select
                id="as-role"
                value={s.signup_role ?? ''}
                onValueChange={(v) => d.change((x) => ((x.signup_role = v || null), x))}
                options={[
                  { value: '', label: 'None until the product gives one' },
                  ...(roles.data ?? []).map((r) => ({ value: r.role, label: r.role })),
                ]}
              />
            </div>
            <div className="flex min-w-[200px] flex-col gap-1.5">
              <label htmlFor="as-invite" className="font-semibold text-heading">
                Invites last
              </label>
              <Select
                id="as-invite"
                value={String(s.invite_days)}
                onValueChange={(v) => d.change((x) => ((x.invite_days = Number(v)), x))}
                options={[1, 3, 7, 14, 30].map((n) => ({ value: String(n), label: n === 1 ? '1 day' : `${n} days` }))}
              />
            </div>
          </div>
        </CardContent>
      </Card>

      <Card aria-labelledby="as-sessions">
        <CardHeader>
          <CardTitle id="as-sessions">Sessions</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-col gap-4">
          <div className="grid gap-4 sm:grid-cols-3">
            <div className="flex flex-col gap-1.5">
              <label htmlFor="as-days" className="font-semibold text-heading">
                Stay signed in for
              </label>
              <Select
                id="as-days"
                value={String(s.session_days)}
                onValueChange={(v) => d.change((x) => ((x.session_days = Number(v)), x))}
                options={[1, 7, 14, 30, 90, 365].map((n) => ({ value: String(n), label: n === 1 ? '1 day' : `${n} days` }))}
              />
              <span className="text-xs text-subtle">Refreshed while they use it</span>
            </div>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="as-idle" className="font-semibold text-heading">
                Sign out when idle for
              </label>
              <Select
                id="as-idle"
                value={s.idle_minutes ? String(s.idle_minutes) : ''}
                onValueChange={(v) => d.change((x) => ((x.idle_minutes = v ? Number(v) : null), x))}
                options={[
                  { value: '', label: 'Never' },
                  { value: '30', label: '30 minutes' },
                  { value: '120', label: '2 hours' },
                  { value: '480', label: '8 hours' },
                  { value: '1440', label: '1 day' },
                ]}
              />
              <span className="text-xs text-subtle">8 hours suits a shared gate tablet</span>
            </div>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="as-access" className="font-semibold text-heading">
                Access tokens last
              </label>
              <Select
                id="as-access"
                value={String(s.access_minutes)}
                onValueChange={(v) => d.change((x) => ((x.access_minutes = Number(v)), x))}
                options={[15, 30, 60, 240].map((n) => ({ value: String(n), label: n < 60 ? `${n} minutes` : n === 60 ? '1 hour' : `${n / 60} hours` }))}
              />
              <span className="text-xs text-subtle">What the backend checks</span>
            </div>
          </div>
          <div className="flex items-center gap-4 border-t border-divider pt-4">
            <div className="flex flex-1 flex-col gap-0.5">
              <span id="as-single" className="text-sm font-extrabold text-heading">
                One device at a time
              </span>
              <span className="text-[13px] text-subtle">Signing in somewhere new signs them out elsewhere.</span>
            </div>
            <Switch
              checked={s.single_session}
              onCheckedChange={(v) => d.change((x) => ((x.single_session = v), x))}
              aria-labelledby="as-single"
            />
          </div>
        </CardContent>
      </Card>

      <Card aria-labelledby="as-guard">
        <CardHeader>
          <CardTitle id="as-guard">Guard against guessing</CardTitle>
        </CardHeader>
        <CardContent className="grid gap-4 text-sm sm:grid-cols-3">
          <div className="flex flex-col gap-1">
            <span className="font-extrabold text-heading">5 wrong passwords</span>
            <span className="text-subtle">lock that account for 15 minutes</span>
          </div>
          <div className="flex flex-col gap-1">
            <span className="font-extrabold text-heading">3 codes an hour</span>
            <span className="text-subtle">per email or phone number</span>
          </div>
          <div className="flex flex-col gap-1">
            <span className="font-extrabold text-heading">30 sign-ins a minute</span>
            <span className="text-subtle">from one address</span>
          </div>
        </CardContent>
      </Card>
    </>
  )
}
