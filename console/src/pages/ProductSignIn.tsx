import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import type * as React from 'react'
import { Navigate, useSearchParams } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input, Label } from '@/components/ui/input'
import { ApiError, api, errorMessage } from '@/lib/api'

/**
 * Floor's hosted sign-in page for products (OIDC). Products send users to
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
      // Only ever back to a web address or this machine: never a script or local scheme.
      const next = new URL(res.redirect, window.location.href)
      if (next.protocol !== 'https:' && next.protocol !== 'http:') {
        throw new Error("This app's return address isn't a web address, so Floor won't go there.")
      }
      window.location.assign(next.toString())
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
  // An AI tool's request is answered in the console, by someone signed in there.
  if (project?.platform) return <Navigate to={`/ai/allow?request=${encodeURIComponent(requestId)}`} replace />
  return (
    <AuthLayout
      features={false}
      badge={
        project ? (
          <>
            <ProjectAvatar slug={project.project_slug} size="sm" />
            {project.project_name}
          </>
        ) : (
          'Floor'
        )
      }
      headline="One account for every product you use."
      body="Sign in once with your Floor account and use it across every product you have access to."
      footer="Secured by Floor · single sign-on for your products"
    >
      <div className="flex w-full max-w-[400px] flex-col gap-[18px]">
        {!requestId || info.error ? (
          <div className="flex flex-col gap-3">
            <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">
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
              <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">
                Sign in to {info.data.project_name}
              </h1>
              <p className="m-0 text-subtle">
                Use your Floor account. You&apos;ll go back to {info.data.return_host} after signing in.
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
                <span className="text-[14px] text-muted-foreground">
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
              <p className="m-0 text-[14px] text-destructive" role="alert">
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
            <p className="m-0 border-t border-divider pt-4 text-[14px] text-muted-foreground">
              {info.data.project_name} never sees your password.
            </p>
          </form>
        )}
      </div>
    </AuthLayout>
  )
}
