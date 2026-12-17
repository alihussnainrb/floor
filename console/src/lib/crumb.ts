import { useEffect, useSyncExternalStore } from 'react'

// The last crumb in the pane header: the one thing a page shows (a device, a deploy, a rule),
// after its group and page. A page names it with `usePaneCrumb`; it clears when the page goes.

let current: string | undefined
const listeners = new Set<() => void>()

function set(v: string | undefined) {
  current = v
  for (const l of listeners) l()
}

/** Names the thing this page shows, for the pane header (`undefined` while it loads). */
export function usePaneCrumb(name: string | undefined) {
  useEffect(() => {
    set(name)
    return () => set(undefined)
  }, [name])
}

/** The name the open page set, if any. */
export function usePaneCrumbValue() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => current,
  )
}
