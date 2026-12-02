import { useState } from 'react'
import type * as React from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input, Label } from '@/components/ui/input'
import { ApiError, api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'

export function Login() {
  const { token, signIn } = useAuth()
  const navigate = useNavigate()
  const location = useLocation()
  const [mode, setMode] = useState<'account' | 'token'>('account')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [adminToken, setAdminToken] = useState('')
  const [remember, setRemember] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const from = (location.state as { from?: string } | null)?.from ?? '/'
  if (token) return <Navigate to={from} replace />

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    if (mode === 'account' && (!email.trim() || !password)) {
      setError('Enter your email and password.')
      return
    }
    if (mode === 'token' && !adminToken.trim()) {
      setError('Paste the admin token.')
      return
    }
    setBusy(true)
    try {
      if (mode === 'account') {
        const res = await api.login(email, password, remember)
        signIn(res.token, remember)
      } else {
        await api.verifyToken(adminToken.trim())
        signIn(adminToken.trim(), remember)
      }
      navigate(from, { replace: true })
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        setError(
          mode === 'account' ? 'Wrong email or password.' : "That token isn't valid for this floord.",
        )
      } else {
        setError(errorMessage(err))
      }
    } finally {
      setBusy(false)
    }
  }

  return (
    <AuthLayout logo>
      <form onSubmit={submit} className="flex w-full max-w-[400px] flex-col gap-[18px]" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">Sign in to Floor</h1>
          <p className="m-0 text-subtle">
            {mode === 'account'
              ? 'Use your InLights operator account.'
              : "Break-glass access with the admin token from floord's configuration."}
          </p>
        </div>

        {mode === 'account' ? (
          <>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="login-email">Email</Label>
              <Input
                id="login-email"
                type="email"
                autoComplete="username"
                placeholder="name@inlights.ai"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                className="min-h-11 text-[15px]"
                autoFocus
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="login-password">Password</Label>
              <PasswordInput
                id="login-password"
                value={password}
                onChange={setPassword}
                autoComplete="current-password"
                invalid={!!error}
              />
            </div>
          </>
        ) : (
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-token">Admin token</Label>
            <PasswordInput
              id="login-token"
              value={adminToken}
              onChange={setAdminToken}
              autoComplete="off"
              invalid={!!error}
            />
          </div>
        )}

        {error ? (
          <p className="m-0 text-[13px] text-destructive" role="alert">
            {error}
          </p>
        ) : null}

        <div className="flex items-center gap-2.5 text-foreground">
          <Checkbox id="login-remember" checked={remember} onCheckedChange={(c) => setRemember(c === true)} />
          <label htmlFor="login-remember" className="cursor-pointer">
            Keep me signed in on this device
          </label>
        </div>

        <Button type="submit" size="lg" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in'}
        </Button>

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-divider pt-4 text-[13px]">
          <span className="text-muted-foreground">
            {mode === 'account' ? 'No account yet? Ask an operator for an invite.' : ''}
          </span>
          <button
            type="button"
            onClick={() => {
              setMode(mode === 'account' ? 'token' : 'account')
              setError(null)
            }}
            className="cursor-pointer font-semibold text-primary hover:text-primary-hover"
          >
            {mode === 'account' ? 'Use the admin token' : 'Use an account'}
          </button>
        </div>
      </form>
    </AuthLayout>
  )
}
