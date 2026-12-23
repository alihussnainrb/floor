import { useQueryClient } from '@tanstack/react-query'
import { WifiOffIcon } from 'lucide-react'
import { useState } from 'react'

import { useNotUpdatingSince } from '@/lib/updating'
import { cn, formatTime } from '@/lib/utils'

/** Shows while the page's refreshes fail and it still has the last answers: how old they are, and ask again. */
export function NotUpdating({ className }: { className?: string }) {
  const since = useNotUpdatingSince()
  const queryClient = useQueryClient()
  const [busy, setBusy] = useState(false)
  if (since === null) return null
  const again = async () => {
    setBusy(true)
    await queryClient.refetchQueries({ type: 'active', predicate: (q) => q.state.status === 'error' }).finally(() => setBusy(false))
  }
  return (
    <button
      type="button"
      onClick={() => void again()}
      disabled={busy}
      title="Floor didn't answer the last refresh. What you see is from then. Press to ask again."
      className={cn(
        'flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-full border border-border bg-transparent px-2.5 text-[12.5px] font-medium text-foreground hover:bg-active disabled:cursor-default',
        className,
      )}
    >
      <WifiOffIcon className="size-3.5 text-warning" aria-hidden="true" />
      <span role="status">{busy ? 'Asking again…' : `Not updating since ${formatTime(new Date(since).toISOString())}`}</span>
    </button>
  )
}
