import { useEffect } from 'react'

/**
 * Let go of a picked row once it's gone from its list (deleted, or filtered out), so it doesn't
 * come back picked when it reappears later. `ids` is undefined until the list has loaded.
 */
export function useForgetGone(picked: string | null, ids: readonly string[] | undefined, forget: () => void) {
  const key = ids?.join('\u0000')
  useEffect(() => {
    if (picked !== null && ids && !ids.includes(picked)) forget()
    // `key` stands for `ids`; `forget` is a fresh closure each render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [picked, key])
}
