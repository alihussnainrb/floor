import { useCallback, useEffect, useSyncExternalStore } from 'react'

/** Whether a CSS media query matches now (and re-renders when that changes). */
export function useMediaQuery(query: string): boolean {
  // A stable subscribe: a new function each render would re-subscribe every render.
  const subscribe = useCallback(
    (onChange: () => void) => {
      const m = window.matchMedia(query)
      m.addEventListener('change', onChange)
      return () => m.removeEventListener('change', onChange)
    },
    [query],
  )
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches, () => false)
}

/** The tab's title: "<page> · Floor". */
export function useDocumentTitle(title: string | undefined) {
  useEffect(() => {
    if (!title) return
    const before = document.title
    document.title = `${title} · Floor`
    return () => {
      document.title = before
    }
  }, [title])
}
