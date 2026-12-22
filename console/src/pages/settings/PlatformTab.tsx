import { TriangleAlertIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { PageSkeleton } from '@/components/ui/skeleton'
import { errorMessage, type ServiceStatus } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useSetAdminToken, useSettings } from '@/lib/queries'
import { formatDate, formatDuration, formatWhen, secondsSince, timeZoneName } from '@/lib/utils'

const statusText: Record<ServiceStatus['status'], { label: string; className: string }> = {
  ok: { label: 'Connected', className: 'text-success' },
  degraded: { label: 'Degraded', className: 'text-warning' },
  down: { label: 'Not answering', className: 'text-destructive' },
  off: { label: 'Off', className: 'text-muted-foreground' },
}

function Facts({ rows }: { rows: [string, React.ReactNode][] }) {
  return (
    <dl className="m-0 grid grid-cols-[minmax(110px,auto)_1fr] gap-x-3 gap-y-2 text-[14px]">
      {rows.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-muted-foreground">{k}</dt>
          <dd className="m-0 break-words text-foreground">{v}</dd>
        </div>
      ))}
    </dl>
  )
}

export function PlatformTab() {
  const settings = useSettings()
  const setToken = useSetAdminToken()
  const [turningOff, setTurningOff] = useState(false)

  if (settings.error) return <p className="m-0 text-destructive">{errorMessage(settings.error)}</p>
  if (settings.isPending) return <PageSkeleton />
  const s = settings.data
  const canTurnOff = s.operators.length > 0

  return (
    <>
      {s.admin_token_enabled && canTurnOff ? (
        <div
          role="alert"
          className="flex flex-wrap items-center gap-3 rounded-xl border border-warning-border bg-warning-bg px-4 py-3.5"
        >
          <TriangleAlertIcon className="size-5 shrink-0 text-warning" aria-hidden="true" />
          <p className="m-0 flex-[1_1_400px] text-warning-ink">
            <strong>The bootstrap admin token is still on.</strong> Now that people sign in with their own accounts, turn it off
            so the only way in is a named account.
          </p>
          <Button variant="secondary" onClick={() => setTurningOff(true)}>
            Turn off
          </Button>
        </div>
      ) : null}
      {setToken.error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {errorMessage(setToken.error)}
        </p>
      ) : null}

      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(440px,100%),1fr))] gap-4">
        <Card aria-labelledby="sp-general">
          <CardHeader>
            <CardTitle id="sp-general">General</CardTitle>
          </CardHeader>
          <CardContent>
            <Facts
              rows={[
                ['Console URL', <span key="u" className="font-mono">{s.public_url}</span>],
                ['Server time zone', s.timezone],
                ['Your time zone', `${timeZoneName()} (times on these pages)`],
                ['Server', s.host],
                ['floord', `v${s.version} · up ${formatDuration(secondsSince(s.started_at))}`],
                ['Database', `${s.database} on the same server`],
              ]}
            />
            <p className="m-0 mt-3 text-[13px] text-muted-foreground">
              Change these in floord.toml (server.public_url) and restart floord.
            </p>
          </CardContent>
        </Card>

        <Card aria-labelledby="sp-services">
          <CardHeader>
            <CardTitle id="sp-services">Connected services</CardTitle>
          </CardHeader>
          <CardContent>
            <ul className="m-0 list-none p-0 text-[14px]">
              {s.services.map((svc) => {
                const st = statusText[svc.status]
                return (
                  <li key={svc.name} className="flex justify-between gap-3 border-b border-divider py-2 last:border-b-0">
                    <div className="min-w-0">
                      <div className="font-medium text-heading">{svc.name}</div>
                      <div className="break-words text-muted-foreground">{svc.detail}</div>
                    </div>
                    <span className={`self-center text-right font-medium whitespace-nowrap ${st.className}`}>
                      {svc.note ?? st.label}
                    </span>
                  </li>
                )
              })}
            </ul>
          </CardContent>
        </Card>

        <Card aria-labelledby="sp-keys">
          <CardHeader>
            <CardTitle id="sp-keys">Keys</CardTitle>
          </CardHeader>
          <CardContent>
            <Facts
              rows={[
                ['Secrets master key', 'From security.master_key, kept outside the database'],
                [
                  'Token signing',
                  `ES256 · ${s.signing_keys} key${s.signing_keys === 1 ? '' : 's'} in the JWKS${s.signing_key_since ? ` · newest from ${formatDate(s.signing_key_since)}` : ''}`,
                ],
                ['Webhook secrets', "One per endpoint · rotate them from the project's webhooks"],
                ['Release signing', "One per project · from the project's releases"],
              ]}
            />
          </CardContent>
        </Card>

        <Card aria-labelledby="sp-access">
          <CardHeader>
            <CardTitle id="sp-access">Access</CardTitle>
            <Button size="sm" variant="secondary" asChild>
              <Link to={paths.people} className="no-underline">
                Invite an operator
              </Link>
            </Button>
          </CardHeader>
          <CardContent className="flex flex-col gap-3 text-[14px]">
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-divider pb-3">
              <div>
                <div className="font-medium text-heading">
                  Bootstrap admin token{' '}
                  {s.admin_token_enabled ? <Badge tone="warning">On</Badge> : <Badge tone="neutral">Off</Badge>}
                </div>
                <div className="text-muted-foreground">
                  From FLOORD_SECURITY__ADMIN_TOKEN · everything ·{' '}
                  {s.admin_token_last_used_at ? `last used ${formatWhen(s.admin_token_last_used_at)}` : 'not used since floord started'}
                </div>
              </div>
              {!s.admin_token_enabled ? (
                <Button size="sm" variant="secondary" disabled={setToken.isPending} onClick={() => setToken.mutate(true)}>
                  Turn back on
                </Button>
              ) : null}
            </div>
            <div className="font-medium text-heading">Operators</div>
            {s.operators.length === 0 ? (
              <p className="m-0 text-subtle">No operator accounts yet; invite one before turning the admin token off.</p>
            ) : (
              <ul className="m-0 flex list-none flex-col gap-1.5 p-0">
                {s.operators.map((o) => (
                  <li key={o.email} className="flex flex-wrap justify-between gap-2">
                    <span>
                      <span className="font-medium text-heading">{o.name}</span>{' '}
                      <span className="text-muted-foreground">{o.email}</span>
                    </span>
                    <span className="text-subtle">
                      {o.last_sign_in_at ? `signed in ${formatWhen(o.last_sign_in_at)}` : 'never signed in'}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </CardContent>
        </Card>
      </div>

      <ConfirmDialog
        open={turningOff}
        onOpenChange={setTurningOff}
        title="Turn off the bootstrap admin token?"
        description={
          <div className="flex flex-col gap-2">
            <p className="m-0">
              Anything still using it (CI, scripts, the CLI logged in with it) stops working at once. Operators sign in
              with their accounts; turn it back on here.
            </p>
            <p className="m-0">
              Floor only lets a signed-in operator do this, so you know your own account works first.
            </p>
          </div>
        }
        confirmLabel="Turn off"
        onConfirm={() => setToken.mutateAsync(false)}
      />
    </>
  )
}
