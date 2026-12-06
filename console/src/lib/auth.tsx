import { useQueryClient } from '@tanstack/react-query'
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react'
import type * as React from 'react'

import { api, configureApi } from '@/lib/api'

// The console holds one bearer token: an operator session (`fls_…`, from email + password) or
// the floord admin token (break-glass). sessionStorage by default, so it goes when the tab
// closes; localStorage with "keep me signed in".
const KEY = 'floor.token'

function readStored(): string | null {
  try {
    return sessionStorage.getItem(KEY) ?? localStorage.getItem(KEY)
  } catch {
    return null
  }
}

function writeStored(token: string | null, remember: boolean) {
  try {
    sessionStorage.removeItem(KEY)
    localStorage.removeItem(KEY)
    if (token) (remember ? localStorage : sessionStorage).setItem(KEY, token)
  } catch {
    // storage unavailable (private mode): the token lives in memory for this tab only
  }
}

// While someone is signed in, this cookie tells floord to answer / with the console rather than
// the public landing page. It's only a hint (no secret): the console still needs the token.
const HINT = 'floor_console'

function writeHint(on: boolean) {
  let remembered = false
  try {
    remembered = localStorage.getItem(KEY) !== null
  } catch {
    // storage unavailable: a cookie for this browser session
  }
  const secure = location.protocol === 'https:' ? '; Secure' : ''
  document.cookie = on
    ? `${HINT}=1; Path=/; SameSite=Lax${remembered ? '; Max-Age=31536000' : ''}${secure}`
    : `${HINT}=; Path=/; Max-Age=0; SameSite=Lax${secure}`
}

interface AuthState {
  token: string | null
  signIn: (token: string, remember: boolean) => void
  /** Ends the session on floord (best effort) and forgets the token. */
  signOut: () => void
}

const AuthContext = createContext<AuthState | null>(null)

export function AuthProvider({ children }: { children: React.ReactNode }) {
  const queryClient = useQueryClient()
  const [token, setToken] = useState<string | null>(readStored)

  const forget = useCallback(() => {
    writeStored(null, false)
    setToken(null)
    queryClient.clear()
  }, [queryClient])

  const signOut = useCallback(() => {
    if (token?.startsWith('fls_')) api.logout().catch(() => {})
    forget()
  }, [token, forget])

  const signIn = useCallback(
    (next: string, remember: boolean) => {
      writeStored(next, remember)
      setToken(next)
      // Someone else signing in on this browser (an invite link opened while signed in) mustn't
      // see what was cached for the last person.
      queryClient.clear()
    },
    [queryClient],
  )

  useEffect(() => writeHint(token !== null), [token])

  // Keep the API client in step with the current token during render, so the first
  // queries after sign-in already carry it. A 401 means the token is dead: just forget it.
  configureApi({ token, onUnauthorized: forget })

  const value = useMemo(() => ({ token, signIn, signOut }), [token, signIn, signOut])
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

export function useAuth() {
  const ctx = useContext(AuthContext)
  if (!ctx) throw new Error('useAuth must be used inside <AuthProvider>')
  return ctx
}
