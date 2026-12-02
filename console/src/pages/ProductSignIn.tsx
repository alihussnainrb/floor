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
  const agent = project?.platform ?? false
  const can = project?.scope === 'floor:read' ? 'read' : 'read and change'
  return (
    <AuthLayout
      features={agent}
      badge={
        agent ? (
          'Floor'
        ) : project ? (
          <>
            <ProjectAvatar slug={project.project_slug} size="sm" />
            {project.project_name}
          </>
        ) : (
          'InLights'
        )
      }
      headline={agent ? 'Let an AI tool work with Floor.' : 'One account for every InLights product.'}
      body={
        agent
          ? 'Sign in with your operator account to let an AI tool use Floor as you. It gets an access token you can revoke at any time in Settings.'
          : 'Sign in once with your InLights account and use it across every InLights product you have access to.'
      }
      footer={
        agent
          ? 'Secured by Floor · only platform operators can sign AI tools in'
          : 'Secured by Floor · single sign-on for InLights products'
      }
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
                {agent ? `Sign in to Floor for ${info.data.client_name}` : `Sign in to ${info.data.project_name}`}
              </h1>
              <p className="m-0 text-subtle">
                {agent
                  ? `This AI tool calls itself “${info.data.client_name}”. It will be able to ${can} Floor as you for 30 days.`
                  : `Use your InLights account. You'll go back to ${info.data.return_host} after signing in.`}
              </p>
              {agent ? (
                <div className="mt-1 rounded-lg border border-warning-border bg-warning-bg px-3 py-2.5 text-[14px] text-warning-ink">
                  <strong>Only continue if you started this</strong> from Claude Code, Codex or
                  another tool on your machine. Your sign-in goes back to{' '}
                  <span className="font-mono break-all">{info.data.return_to || info.data.return_host}</span>.
                </div>
              ) : null}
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
            {agent ? null : (
              <div className="flex items-center gap-2.5 text-foreground">
                <Checkbox id="ps-remember" checked={remember} onCheckedChange={(c) => setRemember(c === true)} />
                <label htmlFor="ps-remember" className="cursor-pointer">
                  Keep me signed in on this device
                </label>
              </div>
            )}
            <Button type="submit" size="lg" disabled={busy}>
              {busy ? 'Signing in…' : 'Sign in'}
            </Button>
            <p className="m-0 border-t border-divider pt-4 text-[14px] text-muted-foreground">
              {agent
                ? `${info.data.client_name} never sees your password, only the access token.`
                : `${info.data.project_name} never sees your password.`}
            </p>
          </form>
        )}
      </div>
    </AuthLayout>
  )
}
