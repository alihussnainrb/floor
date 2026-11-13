import { useEffect } from 'react'
import { useBlocker } from 'react-router'

import { useConfirm } from '@/components/Confirm'

/**
 * While `changed`, leaving loses work: moving to another page in the console asks first (the
 * console's own dialog), and closing or reloading the tab gets the browser's prompt.
 */
export function useUnsavedChanges(changed: boolean, what = 'Your changes') {
  const confirm = useConfirm()
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      changed && currentLocation.pathname !== nextLocation.pathname,
  )

  useEffect(() => {
    if (blocker.state !== 'blocked') return
    void confirm({
      title: 'Leave without saving?',
      description: `${what} aren't saved yet and will be lost.`,
      confirmLabel: 'Leave page',
      onConfirm: async () => undefined,
    }).then((leave) => (leave ? blocker.proceed() : blocker.reset()))
  }, [blocker, confirm, what])

  useEffect(() => {
    if (!changed) return
    const onUnload = (e: BeforeUnloadEvent) => e.preventDefault()
    window.addEventListener('beforeunload', onUnload)
    return () => window.removeEventListener('beforeunload', onUnload)
  }, [changed])
}
