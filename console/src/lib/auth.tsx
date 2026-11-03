import { useQueryClient } from '@tanstack/react-query'
import { createContext, useCallback, useContext, useMemo, useState } from 'react'
import type * as React from 'react'

import { configureApi } from '@/lib/api'

// Phase 0 sign-in: the floord admin token. Replaced by InLights accounts (OIDC) in Phase 1.
// sessionStorage by default (gone when the tab closes); localStorage if "keep me signed in".
const KEY = 'floor.adminToken'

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

interface AuthState {
  token: string | null
  signIn: (token: string, remember: boolean) => void
  signOut: () => void
}

const AuthContext = createContext<AuthState | null>(null)

export function AuthProvider({ children }: { children: React.ReactNode }) {
  const queryClient = useQueryClient()
  const [token, setToken] = useState<string | null>(readStored)

  const signOut = useCallback(() => {
    writeStored(null, false)
    setToken(null)
    queryClient.clear()
  }, [queryClient])

  const signIn = useCallback((next: string, remember: boolean) => {
    writeStored(next, remember)
    setToken(next)
  }, [])

  // Keep the API client in step with the current token during render, so the first
  // queries after sign-in already carry it.
  configureApi({ token, onUnauthorized: signOut })

  const value = useMemo(() => ({ token, signIn, signOut }), [token, signIn, signOut])
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

export function useAuth() {
  const ctx = useContext(AuthContext)
  if (!ctx) throw new Error('useAuth must be used inside <AuthProvider>')
  return ctx
}
