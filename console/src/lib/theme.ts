import { useSyncExternalStore } from 'react'

// The console's two looks (round 3): Graphite, dark, by default, and Porcelain, light. The
// choice is kept in this browser and set on <html data-theme> before the first paint (main.tsx).

export type Theme = 'dark' | 'light'

const KEY = 'floor.theme'
const listeners = new Set<() => void>()

function read(): Theme {
  try {
    return localStorage.getItem(KEY) === 'light' ? 'light' : 'dark'
  } catch {
    return 'dark'
  }
}

/** Puts the saved theme on the page. */
export function applyTheme(theme: Theme = read()) {
  if (theme === 'light') document.documentElement.dataset.theme = 'light'
  else delete document.documentElement.dataset.theme
}

export function setTheme(theme: Theme) {
  try {
    localStorage.setItem(KEY, theme)
  } catch {
    // private window: for this visit only
  }
  applyTheme(theme)
  for (const l of listeners) l()
}

/** The current theme; components that draw in it re-render when it changes. */
export function useTheme(): Theme {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
    () => (document.documentElement.dataset.theme === 'light' ? 'light' : 'dark'),
  )
}
