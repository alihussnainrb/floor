import { useQueryClient } from '@tanstack/react-query'
import { CircleAlertIcon } from 'lucide-react'
import { useState } from 'react'

import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ApiError, errorMessage } from '@/lib/api'
import { cn } from '@/lib/utils'

/**
 * Where something should be and its request failed: what didn't load, why, and "Try again", which
 * asks again for everything on the page that failed. A row for inside a card. Show it for a
 * query's `isLoadingError`: when only a refresh failed, the last answer stays on the page.
 */
export function LoadError({ error, what, className }: { error: unknown; what: string; className?: string }) {
  // Asking again won't change "you may not see this".
  const refused = error instanceof ApiError && error.status === 403
  return (
    <div role="alert" className={cn('flex flex-wrap items-center gap-x-3 gap-y-2.5 px-4 py-3.5', className)}>
      <span aria-hidden="true" className="flex size-8 shrink-0 items-center justify-center rounded-lg bg-destructive-bg text-destructive">
        <CircleAlertIcon className="size-4" />
      </span>
      <div className="min-w-0 flex-[1_1_200px]">
        <div className="text-[14px] font-medium text-heading">{refused ? `You can't see ${what}` : `Couldn't load ${what}`}</div>
        <div className="text-[13px] [overflow-wrap:anywhere] text-muted-foreground">{errorMessage(error)}</div>
      </div>
      {refused ? null : <TryAgain size="sm" />}
    </div>
  )
}

/** Asks again for everything on the page that failed. */
export function TryAgain({ size }: { size?: 'sm' }) {
  const queryClient = useQueryClient()
  const [busy, setBusy] = useState(false)
  const again = async () => {
    setBusy(true)
    await queryClient.refetchQueries({ type: 'active', predicate: (q) => q.state.status === 'error' }).finally(() => setBusy(false))
  }
  return (
    <Button variant="secondary" size={size} disabled={busy} onClick={() => void again()}>
      {busy ? 'Trying…' : 'Try again'}
    </Button>
  )
}

/** The same in a card of its own, where a whole card (or several) should be. */
export function LoadErrorCard(props: { error: unknown; what: string }) {
  return (
    <Card className="gap-0 p-0">
      <LoadError {...props} />
    </Card>
  )
}

/** A page with nothing to show without the answer: its title, so you know where you are, and why. */
export function LoadErrorPage({ title, ...props }: { title: string; error: unknown; what: string }) {
  return (
    <div className="flex flex-col gap-6">
      <PageHeader title={title} />
      <LoadErrorCard {...props} />
    </div>
  )
}
