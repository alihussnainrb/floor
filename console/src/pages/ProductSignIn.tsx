import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import type * as React from 'react'
import { useSearchParams } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input, Label } from '@/components/ui/input'
import { ApiError, api, errorMessage } from '@/lib/api'

/**
 * Floor's hosted sign-in page for InLights products (OIDC). Products send users to
 * `/oauth/authorize`; floord parks the request and sends the browser here.
 */
export function ProductSignIn() {
  const [params] = useSearchParams()
  const requestId = params.get('request') ?? ''
  const info = useQuery({
    queryKey: ['auth-request', requestId],
    queryFn: () => api.authRequest(requestId),
    enabled: !!requestId,
    retry: false,
  })
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [remember, setRemember] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!email.trim() || !password) {
      setError('Enter your email and password.')
      return
    }
    setBusy(true)
    setError(null)
    try {
      const res = await api.authRequestLogin(requestId, email, password, remember)
      window.location.assign(res.redirect)
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 401
          ? 'Wrong email or password.'
          : errorMessage(err),
      )
      setBusy(false)
    }
  }

  const project = info.data
  return (
    <AuthLayout
      badge={
        project ? (
          <>
            <ProjectAvatar slug={project.project_slug} size="sm" />
            {project.project_name}
          </>
        ) : (
          'InLights'
        )
      }
      headline="One account for every InLights product."
      body="Sign in once with your InLights account and use it across every InLights product you have access to."
      footer="Secured by Floor · single sign-on for InLights products"
    >
      <div className="flex w-full max-w-[400px] flex-col gap-[18px]">
        {!requestId || info.error ? (
          <div className="flex flex-col gap-3">
            <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
              This sign-in link expired
            </h1>
            <p className="m-0 text-subtle">
              {info.error
                ? errorMessage(info.error)
                : 'Open the app you were signing in to and start again.'}
            </p>
          </div>
        ) : info.isPending ? (
          <p className="m-0 text-muted-foreground">Loading…</p>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-[18px]" noValidate>
            <div className="flex flex-col gap-1.5">
              <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
                Sign in to {info.data.project_name}
              </h1>
              <p className="m-0 text-subtle">
                Use your InLights account. You'll go back to {info.data.return_host} after signing
                in.
              </p>
            </div>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="ps-email">Email</Label>
              <Input
                id="ps-email"
                type="email"
                autoComplete="username"
                placeholder="name@company.pk"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                className="min-h-11 text-[15px]"
                autoFocus
              />
            </div>
            <div className="flex flex-col gap-1.5">
              <div className="flex items-baseline justify-between">
                <Label htmlFor="ps-password">Password</Label>
                <span className="text-[13px] text-muted-foreground">
                  Forgot it? Ask your administrator.
                </span>
              </div>
              <PasswordInput
                id="ps-password"
                value={password}
                onChange={setPassword}
                autoComplete="current-password"
                invalid={!!error}
              />
            </div>
            {error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
                {error}
              </p>
            ) : null}
            <div className="flex items-center gap-2.5 text-foreground">
              <Checkbox id="ps-remember" checked={remember} onCheckedChange={(c) => setRemember(c === true)} />
              <label htmlFor="ps-remember" className="cursor-pointer">
                Keep me signed in on this device
              </label>
            </div>
            <Button type="submit" size="lg" disabled={busy}>
              {busy ? 'Signing in…' : 'Sign in'}
            </Button>
            <p className="m-0 border-t border-divider pt-4 text-[13px] text-muted-foreground">
              {info.data.project_name} never sees your password.
            </p>
          </form>
        )}
      </div>
    </AuthLayout>
  )
}
