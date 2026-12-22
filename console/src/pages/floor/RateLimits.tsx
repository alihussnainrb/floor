import { LoadError } from '@/components/layout/LoadError'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { toast } from '@/components/ui/toast'
import { SkeletonRows } from '@/components/ui/skeleton'
import { errorMessage } from '@/lib/api'
import { useRateLimits, useResetLimits } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

/** "12m", "40s", or that it has passed. */
function left(s: number) {
  if (s <= 0) return 'window ended'
  return s < 90 ? `${s}s` : `${Math.round(s / 60)}m`
}

/** The throttles, kept in the database: a locked-out person is let back in from here. */
export function RateLimits() {
  const list = useRateLimits()
  const reset = useResetLimits()
  const clear = (key?: string) =>
    reset.mutate(key, {
      onSuccess: (r) => toast.success(key ? 'Reset' : 'All reset', `${r.cleared} cleared.`),
      onError: (e) => toast.error('Not reset', errorMessage(e)),
    })
  const rows = list.data?.limits ?? []
  return (
    <>
      <PageHeader
        title="Rate limits"
        description="Sign-in and request throttles, kept in the database so a restart doesn't clear them. Reset one when someone is locked out."
        actions={
          <Button variant="secondary" disabled={reset.isPending || rows.length === 0} onClick={() => clear()}>
            Reset all
          </Button>
        }
      />
      <Card className="overflow-hidden">
        <div className="border-b border-divider px-4 py-3.5">
          <h2 className="m-0 text-base font-medium">Counted now</h2>
        </div>
        {list.isLoadingError ? (
          <LoadError error={list.error} what="the limits" />
        ) : list.isPending ? (
          <SkeletonRows />
        ) : rows.length === 0 ? (
          <p className="m-0 p-5 text-subtle">Nothing is being throttled.</p>
        ) : (
          <ul className="m-0 list-none p-0">
            {rows.map((l) => (
              <li key={l.key} className="flex flex-wrap items-center justify-between gap-3 border-b border-divider px-4 py-3 last:border-b-0">
                <div className="min-w-0 flex-[1_1_320px]">
                  <code className="font-mono text-[14px] break-all text-heading">{l.key}</code>
                  <div className="text-[14px] text-muted-foreground">
                    {l.count} attempts · resets in {left(l.seconds_left)} · since {formatWhen(l.window_start)}
                  </div>
                </div>
                <Button size="sm" variant="secondary" disabled={reset.isPending} onClick={() => clear(l.key)}>
                  Reset
                </Button>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  )
}
