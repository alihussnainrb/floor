import { useEffect, useState } from 'react'

/** `value`, once it has held still for `ms`: what's typed goes to the server a word at a time. */
export function useDebounced<T>(value: T, ms = 250): T {
  const [settled, setSettled] = useState(value)
  useEffect(() => {
    const t = setTimeout(() => setSettled(value), ms)
    return () => clearTimeout(t)
  }, [value, ms])
  return settled
}
