import type * as React from 'react'
import { useState } from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage, type SignupMode } from '@/lib/api'
import { useAuthStats, useProjectRoles } from '@/lib/queries'
import { paths } from '@/lib/paths'
import { useScopedProject } from '@/lib/scope'
import { cn } from '@/lib/utils'

import { useSettingsDraft } from './draft'

const MODES: { value: SignupMode; title: string; body: string }[] = [
  { value: 'invite', title: 'Invited people only', body: 'An admin invites them, from Users or from the product with cx.grant.' },
  { value: 'domains', title: 'Anyone at these domains', body: 'People with an email at one of these domains sign up themselves. Everyone else needs an invite.' },
  { value: 'open', title: 'Anyone', body: 'A sign-up page or call makes the account; the product gives them a role.' },
]

function Panel({ id, title, children }: { id: string; title: string; children: React.ReactNode }) {
  return (
    <Card className="gap-0 overflow-hidden p-0" aria-labelledby={id}>
      <div className="border-b border-divider px-5 py-3.5">
        <h2 id={id} className="m-0 text-[15px] font-medium text-heading">
          {title}
        </h2>
      </div>
      {children}
    </Card>
  )
}

/** A setting: its words on the left, its control on the right. */
function Row({ id, title, note, children }: { id: string; title: string; note: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-x-6 gap-y-3 border-divider px-5 py-4 [&:not(:last-child)]:border-b">
      <div className="flex min-w-[240px] flex-1 flex-col gap-0.5">
        <label htmlFor={id} id={`${id}-l`} className="text-[14.5px] font-medium text-heading">
          {title}
        </label>
        <span className="text-[13.5px] text-muted-foreground">{note}</span>
      </div>
      <div className="flex w-[240px] max-w-full justify-end">{children}</div>
    </div>
  )
}

function RailRow({ k, children }: { k: string; children: React.ReactNode }) {
  return (
    <div className="flex items-baseline gap-3">
      <dt className="w-[132px] shrink-0 text-muted-foreground">{k}</dt>
      <dd className="m-0 min-w-0 text-ink tabular-nums">{children}</dd>
    </div>
  )
}

/** Auth › Sign-ups and sessions. */
export function AuthSignups() {
  const { project, loading } = useScopedProject()
  const slug = project?.slug ?? ''
  const d = useSettingsDraft(slug)
  const roles = useProjectRoles(slug)
  const stats = useAuthStats(slug)
  const [domains, setDomains] = useState<string | null>(null)
  if (loading || !project) return <p className="text-muted-foreground">Loading…</p>
  if (d.saved.error) return <p className="text-destructive">{errorMessage(d.saved.error)}</p>
  const s = d.current
  if (!s) return <p className="text-muted-foreground">Loading…</p>
  const domainText = domains ?? s.signup_domains.join(', ')
  const st = stats.data
  const days = (n: number) => (n === 1 ? '1 day' : `${n} days`)

  return (
    <div className="flex flex-col gap-6">
      <PageHeader
        title="Sign-ups and sessions"
        description="Who may make an account, how long they stay signed in, and what stops guessing."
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
              <Button onClick={() => void d.save().then(() => setDomains(null))} disabled={d.put.isPending}>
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
          <Panel id="as-who" title="Who can make an account">
            <div role="radiogroup" aria-labelledby="as-who" className="flex flex-col gap-2.5 px-5 py-4">
              {MODES.map((m) => {
                const on = s.signup === m.value
                return (
                  <div
                    key={m.value}
                    className={cn(
                      'flex flex-col gap-3 rounded-xl border px-4 py-3.5',
                      on ? 'border-[color-mix(in_oklab,var(--primary)_55%,var(--border))] bg-accent' : 'border-border hover:bg-active',
                    )}
                  >
                    <button
                      type="button"
                      role="radio"
                      aria-checked={on}
                      onClick={() => d.change((x) => ((x.signup = m.value), x))}
                      className="flex cursor-pointer items-start gap-3 border-0 bg-transparent p-0 text-left"
                    >
                      <span
                        aria-hidden="true"
                        className={cn('mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border', on ? 'border-primary' : 'border-input')}
                      >
                        {on ? <span className="size-2 rounded-full bg-primary" /> : null}
                      </span>
                      <span className="flex flex-col gap-0.5">
                        <span className="text-[14.5px] font-medium text-heading">{m.title}</span>
                        <span className="text-[13.5px] text-muted-foreground">{m.body}</span>
                      </span>
                    </button>
                    {on && m.value === 'domains' ? (
                      <div className="flex flex-col gap-1 pl-[30px]">
                        <Input
                          id="as-domains"
                          aria-label="Domains, separated by commas"
                          className="font-mono text-[13px]"
                          value={domainText}
                          placeholder="gulbergresidency.pk, modeltown.pk"
                          onChange={(e) => {
                            setDomains(e.target.value)
                            const list = e.target.value
                              .split(',')
                              .map((x) => x.trim())
                              .filter(Boolean)
                            d.change((x) => ((x.signup_domains = list), x))
                          }}
                        />
                        <span className="text-[12.5px] text-faint">Separated by commas.</span>
                      </div>
                    ) : null}
                  </div>
                )
              })}
            </div>
            <div className="border-t border-divider">
              <Row id="as-role" title="A new account's role" note="What someone who signs up themselves may do, until the product gives them more.">
                <Select
                  id="as-role"
                  className="w-full"
                  value={s.signup_role ?? ''}
                  onValueChange={(v) => d.change((x) => ((x.signup_role = v || null), x))}
                  options={[{ value: '', label: 'None, the product decides' }, ...(roles.data ?? []).map((r) => ({ value: r.role, label: r.role }))]}
                />
              </Row>
              <Row id="as-invite" title="Invites last" note="An unused invitation link stops working after this.">
                <Select
                  id="as-invite"
                  className="w-full"
                  value={String(s.invite_days)}
                  onValueChange={(v) => d.change((x) => ((x.invite_days = Number(v)), x))}
                  options={[1, 3, 7, 14, 30].map((n) => ({ value: String(n), label: days(n) }))}
                />
              </Row>
            </div>
          </Panel>

          <Panel id="as-sessions" title="Sessions">
            <Row id="as-days" title="Stay signed in for" note="Refreshed while they use it.">
              <Select
                id="as-days"
                className="w-full"
                value={String(s.session_days)}
                onValueChange={(v) => d.change((x) => ((x.session_days = Number(v)), x))}
                options={[1, 7, 14, 30, 90, 365].map((n) => ({ value: String(n), label: days(n) }))}
              />
            </Row>
            <Row id="as-idle" title="Sign out when idle" note="8 hours suits a shared tablet in a crew van.">
              <Select
                id="as-idle"
                className="w-full"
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
            </Row>
            <Row id="as-access" title="Access tokens last" note="How long the token your backend checks stays good before a refresh.">
              <Select
                id="as-access"
                className="w-full"
                value={String(s.access_minutes)}
                onValueChange={(v) => d.change((x) => ((x.access_minutes = Number(v)), x))}
                options={[15, 30, 60, 240].map((n) => ({ value: String(n), label: n < 60 ? `${n} minutes` : n === 60 ? '1 hour' : `${n / 60} hours` }))}
              />
            </Row>
            <Row id="as-single" title="One session at a time" note="Signing in somewhere new signs them out elsewhere.">
              <Switch id="as-single" checked={s.single_session} onCheckedChange={(v) => d.change((x) => ((x.single_session = v), x))} aria-labelledby="as-single-l" />
            </Row>
          </Panel>

          <Panel id="as-guard" title="Guard against guessing">
            {[
              ['Lock after wrong passwords', '5 tries locks that account’s password sign-in for 15 minutes, not the whole account.'],
              ['Limit codes', '3 codes an hour to one email address or phone number.'],
              ['Limit sign-ins', '30 sign-ins a minute from one IP address.'],
            ].map(([t, n]) => (
              <div key={t} className="flex flex-wrap items-center gap-x-6 gap-y-2 border-divider px-5 py-4 [&:not(:last-child)]:border-b">
                <div className="flex min-w-[240px] flex-1 flex-col gap-0.5">
                  <span className="text-[14.5px] font-medium text-heading">{t}</span>
                  <span className="text-[13.5px] text-muted-foreground">{n}</span>
                </div>
                <span className="text-[13px] text-faint">Set by Floor</span>
              </div>
            ))}
          </Panel>
        </div>

        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Right now</h3>
            <dl className="m-0 flex flex-col gap-2.5">
              <RailRow k="People">{st ? st.users.toLocaleString() : '…'}</RailRow>
              <RailRow k="Signed in this week">{st ? st.signed_in_week.toLocaleString() : '…'}</RailRow>
              <RailRow k="Invites waiting">{st ? st.invited.toLocaleString() : '…'}</RailRow>
              <RailRow k="Failed today">{st ? st.failed_today.toLocaleString() : '…'}</RailRow>
            </dl>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">What the backend checks</h3>
            <span className="text-[13.5px] text-muted-foreground">
              <code className="font-mono text-[12.5px] text-ink">cx.user()</code> checks the token&apos;s signature and expiry on every call. Nothing to set up.
            </span>
          </section>
          <section className="flex flex-col gap-2">
            <h3 className="m-0 text-[12px] font-medium text-faint">Ending sessions</h3>
            <span className="text-[13.5px] text-muted-foreground">
              Sign one person out everywhere from their row in{' '}
              <Link to={paths.authUsers(slug)} className="text-ink">
                Users
              </Link>
              . Their access token stops at its next refresh.
            </span>
          </section>
        </aside>
      </div>
    </div>
  )
}
