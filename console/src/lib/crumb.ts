import { createContext, useEffect, useSyncExternalStore } from 'react'

/** On a phone: the title the bar at the top already shows, so the page doesn't repeat it. */
export const BarTitle = createContext<string | undefined>(undefined)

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

// Steps through the list the page came from ("3 of 298" with up/down), shown at the right of the
// pane header. A row page sets it with `usePaneStepper`; it clears when the page goes.

export interface PaneStepper {
  index: number
  total: number
  prev?: string
  next?: string
}

let stepper: PaneStepper | undefined
const stepListeners = new Set<() => void>()

function setStepper(v: PaneStepper | undefined) {
  stepper = v
  for (const l of stepListeners) l()
}

export function usePaneStepper(v: PaneStepper | undefined) {
  const key = v ? `${v.index}/${v.total}/${v.prev}/${v.next}` : ''
  useEffect(() => {
    setStepper(v)
    return () => setStepper(undefined)
    // The key stands for v's contents.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
}

export function usePaneStepperValue() {
  return useSyncExternalStore(
    (l) => {
      stepListeners.add(l)
      return () => stepListeners.delete(l)
    },
    () => stepper,
  )
}
