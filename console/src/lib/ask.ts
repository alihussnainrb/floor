import { useSyncExternalStore } from 'react'

// Pages ask the assistant something ("Ask Floor why") without holding it: the shell has it, and
// says here how to ask while there is one.

type Ask = (question: string) => void

let current: Ask | undefined
const listeners = new Set<() => void>()

function set(v: Ask | undefined) {
  current = v
  for (const l of listeners) l()
}

/** The shell answers from now on; call what it returns when it no longer does. */
export function answerAsks(ask: Ask) {
  set(ask)
  return () => {
    if (current === ask) set(undefined)
  }
}

/** Opens the assistant with a question; undefined where there is none, so nothing offers it. */
export function useAskFloor(): Ask | undefined {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => current,
  )
}
