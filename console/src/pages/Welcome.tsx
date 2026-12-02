import { useQuery } from '@tanstack/react-query'
import { CheckCircle2Icon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'
import { Link, useLocation, useParams } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { Button } from '@/components/ui/button'
import { Field, Input } from '@/components/ui/input'
import { api, errorMessage, type User } from '@/lib/api'
import { formatDateTime } from '@/lib/utils'

const MIN_PASSWORD = 10

/** Opened from an invite or password-reset link: set a password, then sign in. */
export function Welcome() {
  // `/welcome#flk_…`: the fragment never reaches a server or its logs. (Older links carried
  // the token in the path.)
  const { token: fromPath = '' } = useParams()
  const { hash } = useLocation()
  const token = hash.length > 1 ? decodeURIComponent(hash.slice(1)) : fromPath
  const info = useQuery({
    queryKey: ['link', token],
    queryFn: () => api.linkInfo(token),
    retry: false,
  })
  const [name, setName] = useState<string | null>(null)
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [touched, setTouched] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [done, setDone] = useState<User | null>(null)

  const passwordError =
    password.length < MIN_PASSWORD ? `Use at least ${MIN_PASSWORD} characters.` : null
  const confirmError = confirm !== password ? "The passwords don't match." : null

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (passwordError || confirmError) return
    setBusy(true)
    setError(null)
    try {
      const user = await api.redeemLink(token, password, name?.trim() || undefined)
      setDone(user)
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  if (done) {
    return (
      <AuthLayout logo>
        <div className="flex w-full max-w-[400px] flex-col items-start gap-4">
          <CheckCircle2Icon className="size-10 text-success" aria-hidden="true" />
          <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
            You're all set, {done.name.split(' ')[0]}
          </h1>
          <p className="m-0 text-subtle">
            {done.operator
              ? 'Your password is saved. Sign in to the Floor console with your email.'
              : 'Your InLights account is ready. Use it to sign in to the InLights products you have access to.'}
          </p>
          {done.operator ? (
            <Button asChild size="lg">
              <Link to="/login">Sign in to Floor</Link>
            </Button>
          ) : null}
        </div>
      </AuthLayout>
    )
  }

  return (
    <AuthLayout logo>
      <div className="flex w-full max-w-[400px] flex-col gap-[18px]">
        {info.isPending ? (
          <p className="m-0 text-muted-foreground">Checking your link…</p>
        ) : info.error ? (
          <div className="flex flex-col gap-3">
            <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
              This link doesn't work
            </h1>
            <p className="m-0 text-subtle">{errorMessage(info.error)}</p>
            <Link to="/login" className="font-semibold text-primary">
              Go to sign-in
            </Link>
          </div>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-[18px]" noValidate>
            <div className="flex flex-col gap-1.5">
              <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
                {info.data.kind === 'invite' ? 'Welcome to InLights' : 'Choose a new password'}
              </h1>
              <p className="m-0 text-subtle">
                {info.data.kind === 'invite'
                  ? `Set a password for ${info.data.email}${info.data.org ? ` (${info.data.org})` : ''}.`
                  : `For ${info.data.email}. Your other sessions will be signed out.`}{' '}
                This link works until {formatDateTime(info.data.expires_at)}.
              </p>
            </div>
            {info.data.kind === 'invite' ? (
              <Field label="Your name" htmlFor="wl-name">
                <Input
                  id="wl-name"
                  value={name ?? info.data.name}
                  onChange={(e) => setName(e.target.value)}
                  autoComplete="name"
                  className="min-h-11 text-[15px]"
                />
              </Field>
            ) : null}
            <input type="email" value={info.data.email} autoComplete="username" readOnly hidden />
            <Field
              label="New password"
              htmlFor="wl-password"
              hint={`At least ${MIN_PASSWORD} characters. A short sentence works well.`}
              error={touched ? passwordError : null}
            >
              <PasswordInput
                id="wl-password"
                value={password}
                onChange={setPassword}
                autoComplete="new-password"
                invalid={touched && !!passwordError}
              />
            </Field>
            <Field
              label="Confirm password"
              htmlFor="wl-confirm"
              error={touched ? confirmError : null}
            >
              <PasswordInput
                id="wl-confirm"
                value={confirm}
                onChange={setConfirm}
                autoComplete="new-password"
                invalid={touched && !!confirmError}
              />
            </Field>
            {error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
                {error}
              </p>
            ) : null}
            <Button type="submit" size="lg" disabled={busy}>
              {busy ? 'Saving…' : 'Save password'}
            </Button>
          </form>
        )}
      </div>
    </AuthLayout>
  )
}
