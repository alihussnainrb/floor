import { CheckIcon } from 'lucide-react'
import { useEffect, useState } from 'react'

import { errorMessage } from '@/lib/api'

/**
 * Beside a control that saves as it changes (a switch, a select): "Saving…", then "Saved" for a
 * moment, or the error. Pass the mutation driving it.
 */
export function SaveState({
  m,
}: {
  m: { isPending: boolean; isSuccess: boolean; error: unknown; submittedAt: number }
}) {
  const [shown, setShown] = useState(false)
  useEffect(() => {
    if (!m.isSuccess) return
    setShown(true)
    const t = setTimeout(() => setShown(false), 2500)
    return () => clearTimeout(t)
  }, [m.isSuccess, m.submittedAt])

  return (
    <span role="status" className="text-[13px] font-semibold">
      {m.isPending ? (
        <span className="text-muted-foreground">Saving…</span>
      ) : m.error ? (
        <span className="text-destructive">{errorMessage(m.error)}</span>
      ) : shown ? (
        <span className="inline-flex items-center gap-1 text-success">
          <CheckIcon className="size-3.5" aria-hidden="true" />
          Saved
        </span>
      ) : null}
    </span>
  )
}
