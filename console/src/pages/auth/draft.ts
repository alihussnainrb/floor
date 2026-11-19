import { useState } from 'react'

import type { AuthSettings } from '@/lib/api'
import { useAuthSettings, usePutAuthSettings } from '@/lib/queries'

/**
 * A project's Auth settings being edited: the saved ones until something changes, then the
 * draft. `save()` sends the whole draft.
 */
export function useSettingsDraft(slug: string) {
  const saved = useAuthSettings(slug)
  const put = usePutAuthSettings(slug)
  const [draft, setDraft] = useState<AuthSettings | null>(null)
  const current = draft ?? saved.data ?? null
  const dirty = draft !== null && JSON.stringify(draft) !== JSON.stringify(saved.data)
  return {
    saved,
    put,
    current,
    dirty,
    change: (f: (s: AuthSettings) => AuthSettings) => {
      if (current) setDraft(f(structuredClone(current)))
    },
    save: async () => {
      if (!current) return
      await put.mutateAsync(current)
      setDraft(null)
    },
    discard: () => setDraft(null),
  }
}

/** Methods that are on, in words: "email and password, email code". */
export function methodsOn(s: AuthSettings): string[] {
  const on: string[] = []
  if (s.methods.email_password.on) on.push('email and password')
  if (s.methods.username_password.on) on.push('username and password')
  if (s.methods.email_code.on) on.push('email code')
  if (s.methods.phone_code.on) on.push('phone code')
  return on
}
