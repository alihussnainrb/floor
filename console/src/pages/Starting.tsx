import { useEffect } from 'react'

import { FloorMark } from '@/components/brand/FloorLogo'
import { Button } from '@/components/ui/button'
import { errorMessage } from '@/lib/api'
import { useDocumentTitle } from '@/lib/media'

/** While the console asks who's signed in. Most answers come too fast for it to show. */
export function Starting() {
  return (
    <div role="status" className="grid min-h-dvh place-items-center">
      <span className="animate-in fade-in fill-mode-both delay-500 duration-500">
        <span className="block animate-pulse">
          <FloorMark size={36} />
        </span>
      </span>
      <span className="sr-only">Loading</span>
    </div>
  )
}

/** Floor didn't answer the console's first question, so no page can open. It keeps asking. */
export function Unreachable({ error, retry, busy }: { error: unknown; retry: () => void; busy: boolean }) {
  useDocumentTitle("Can't reach Floor")
  useEffect(() => {
    const again = setInterval(retry, 10_000)
    return () => clearInterval(again)
  }, [retry])
  return (
    <div className="grid min-h-dvh place-items-center p-6">
      <div className="flex w-full max-w-[400px] flex-col items-start gap-3">
        <FloorMark size={36} />
        <h1 className="m-0 mt-1 text-[22px] font-semibold tracking-[-0.02em] text-heading">The console can&apos;t open yet</h1>
        <p className="m-0 text-muted-foreground" role="alert">
          {errorMessage(error)}
        </p>
        <p className="m-0 text-muted-foreground">This page tries again every 10 seconds.</p>
        <Button variant="secondary" className="mt-1" disabled={busy} onClick={retry}>
          {busy ? 'Trying…' : 'Try now'}
        </Button>
      </div>
    </div>
  )
}
