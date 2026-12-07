import { useQuery } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import type * as React from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Input, Label } from '@/components/ui/input'
import { ApiError, type LoginResponse, api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { passkeyError, passkeysSupported, signInWithPasskey, usedPasskeyHere } from '@/lib/passkeys'
import { cn } from '@/lib/utils'

type Mode = 'password' | 'link' | 'sent' | 'finishing' | 'token'

const REMEMBER = 'floor.signin.remember'
const FROM = 'floor.signin.from'

function stored(store: () => Storage, key: string): string | null {
  try {
    return store().getItem(key)
  } catch {
    return null
  }
}

function store(s: () => Storage, key: string, value: string) {
  try {
    s().setItem(key, value)
  } catch {
    // private window: forget it
  }
}

/** What an emailed link or GitHub put in the address: `#link=…`, `#github=…` or `#error=…`. */
function readHash(): { link?: string; github?: string; error?: string } {
  const h = new URLSearchParams(window.location.hash.slice(1))
  return {
    link: h.get('link') ?? undefined,
    github: h.get('github') ?? undefined,
    error: h.get('error') ?? undefined,
  }
}

function PasskeyIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="9" cy="8" r="4" />
      <path d="M2 21c.7-3.6 3.5-6 7-6 1.4 0 2.7.4 3.8 1" />
      <circle cx="18" cy="14" r="2.5" />
      <path d="M18 16.5V22M18 19.5h2" />
    </svg>
  )
}

function MailIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <path d="m3 7 9 6 9-6" />
    </svg>
  )
}

function GitIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="6" cy="6" r="2" />
      <circle cx="6" cy="18" r="2" />
      <circle cx="18" cy="8" r="2" />
      <path d="M6 8v8" />
      <path d="M18 10c0 4-6 3-10 6" />
    </svg>
  )
}

/** The card's big buttons: 44px (48 for the first choice), rounded like the inputs. */
const big = 'w-full gap-3 rounded-[16px] text-[15px]'

function Or() {
  return (
    <div className="flex items-center gap-4 text-[13px] text-muted-foreground" aria-hidden="true">
      <span className="h-px flex-1 bg-border" />
      or
      <span className="h-px flex-1 bg-border" />
    </div>
  )
}

export function Login() {
  const { token, signIn } = useAuth()
  const navigate = useNavigate()
  const location = useLocation()
  const methods = useQuery({ queryKey: ['auth', 'methods'], queryFn: api.signInMethods, staleTime: 60_000 })
  const [hash] = useState(readHash)
  const [mode, setMode] = useState<Mode>(() => (hash.link || hash.github ? 'finishing' : 'password'))
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [adminToken, setAdminToken] = useState('')
  const [remember, setRemember] = useState(() => stored(() => localStorage, REMEMBER) === '1')
  const [error, setError] = useState<string | null>(hash.error ?? null)
  const [busy, setBusy] = useState<null | 'passkey' | 'link' | 'github' | 'password'>(null)
  const started = useRef(false)

  const from =
    (location.state as { from?: string } | null)?.from ?? stored(() => sessionStorage, FROM) ?? '/'

  function done(res: LoginResponse, keep: boolean) {
    try {
      sessionStorage.removeItem(FROM)
    } catch {
      // nothing to forget
    }
    signIn(res.token, keep)
    navigate(from, { replace: true })
  }

  // A link from the email, or the way back from GitHub: sign in with it once.
  useEffect(() => {
    if (window.location.hash) window.history.replaceState(window.history.state, '', window.location.pathname)
    if (started.current || (!hash.link && !hash.github)) return
    started.current = true
    const keep = stored(() => localStorage, REMEMBER) === '1'
    const finish = hash.link ? api.redeemSignInLink(hash.link, keep) : api.finishGithub(hash.github ?? '')
    finish.then(
      (res) => done(res, keep),
      (err) => {
        setError(errorMessage(err))
        setMode('password')
      },
    )
    // Once, on arrival.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // A link opened while this page is already open changes only the hash: start over with it.
  useEffect(() => {
    const again = () => {
      const h = readHash()
      if (h.link || h.github || h.error) window.location.reload()
    }
    window.addEventListener('hashchange', again)
    return () => window.removeEventListener('hashchange', again)
  }, [])

  if (token && mode !== 'finishing') return <Navigate to={from} replace />

  function keep(on: boolean) {
    setRemember(on)
    store(() => localStorage, REMEMBER, on ? '1' : '0')
  }

  async function passkey() {
    setError(null)
    setBusy('passkey')
    try {
      done(await signInWithPasskey(remember), remember)
    } catch (err) {
      setError(passkeyError(err) ?? errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  async function emailLink(e: React.FormEvent) {
    e.preventDefault()
    if (!email.trim()) {
      setError('Enter your work email.')
      return
    }
    setError(null)
    setBusy('link')
    try {
      await api.emailSignInLink(email.trim())
      setMode('sent')
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  function github() {
    setBusy('github')
    store(() => sessionStorage, FROM, from)
    window.location.assign(`/v1/auth/github/start?remember=${remember}`)
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setError(null)
    if (mode === 'password' && (!email.trim() || !password)) {
      setError('Enter your email and password.')
      return
    }
    if (mode === 'token' && !adminToken.trim()) {
      setError('Paste the admin token.')
      return
    }
    setBusy('password')
    try {
      if (mode === 'password') {
        done(await api.login(email, password, remember), remember)
      } else {
        await api.verifyToken(adminToken.trim())
        signIn(adminToken.trim(), remember)
        navigate(from, { replace: true })
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 401) {
        setError(mode === 'password' ? 'Wrong email or password.' : "That token isn't valid for this floord.")
      } else {
        setError(errorMessage(err))
      }
    } finally {
      setBusy(null)
    }
  }

  // Email and password always; the rest only once this Floor has them set up (passkeys turned
  // on, email it can send, a GitHub app).
  const m = methods.data
  const canPasskey = passkeysSupported() && m?.passkey === true
  const canLink = !!m?.email_link
  const canGithub = !!m?.github
  const others = canPasskey || canLink || canGithub

  const alert = error ? (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {error}
    </p>
  ) : null

  const remembered = (
    <div className="flex items-center gap-2.5 text-[14px] text-foreground">
      <Checkbox id="login-remember" checked={remember} onCheckedChange={(c) => keep(c === true)} />
      <label htmlFor="login-remember" className="cursor-pointer">
        Keep me signed in
      </label>
    </div>
  )

  const switchTo = (next: Mode) => () => {
    setMode(next)
    setError(null)
  }
  const linkButton = 'cursor-pointer border-0 bg-transparent p-0 text-[14px] font-medium text-primary hover:text-primary-hover'

  const footer = (
    <>
      <span>
        Self-hosted at <span className="font-mono text-foreground">{window.location.host}</span>
      </span>
      <span>For Floor super admins and invited members only</span>
      <span>
        Locked out? <span className="text-foreground">Ask a super admin to reset your password</span>
      </span>
    </>
  )

  if (mode === 'finishing') {
    return (
      <AuthLayout logo footer={footer}>
        <div className="flex flex-col gap-1.5" role="status">
          <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">Signing you in…</h1>
          <p className="m-0 text-[14px] text-subtle">
            {hash.github ? 'GitHub sent you back. One moment.' : 'Checking the link from your email.'}
          </p>
        </div>
      </AuthLayout>
    )
  }

  if (mode === 'sent') {
    return (
      <AuthLayout logo footer={footer}>
        <div className="flex flex-col gap-1.5" role="status">
          <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">Check your email</h1>
          <p className="m-0 text-[14px] text-subtle">
            If <span className="font-medium text-foreground">{email.trim()}</span> belongs to a Floor operator, a
            link to sign in is on its way. It works once, in the next 15 minutes, in any browser.
          </p>
        </div>
        <Button variant="ghost" className={cn(big, 'min-h-11 bg-active hover:bg-border')} onClick={switchTo('password')}>
          Use another way
        </Button>
      </AuthLayout>
    )
  }

  if (mode !== 'link') {
    return (
      <AuthLayout logo footer={footer}>
        <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
          <div className="flex flex-col gap-1.5">
            <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">Sign in to Floor</h1>
            <p className="m-0 text-[14px] text-subtle">
              {mode === 'password'
                ? 'With your email and password.'
                : "Break-glass access with the admin token from floord's configuration."}
            </p>
          </div>
          {mode === 'password' ? (
            <>
              <div className="flex flex-col gap-1.5">
                <Label htmlFor="login-email">Work email</Label>
                <Input
                  id="login-email"
                  type="email"
                  autoComplete="username"
                  placeholder="you@company.com"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  className="h-11 rounded-[16px] bg-inner text-[15px]"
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
              <PasswordInput id="login-token" value={adminToken} onChange={setAdminToken} autoComplete="off" invalid={!!error} />
            </div>
          )}
          {alert}
          {remembered}
          <Button type="submit" className={cn(big, 'min-h-12')} disabled={!!busy}>
            {busy === 'password' ? 'Signing in…' : 'Sign in'}
          </Button>
          {mode === 'password' && others ? (
            <>
              <Or />
              {canPasskey ? (
                <div className="flex flex-col gap-2">
                  <Button type="button" variant="ghost" className={cn(big, 'min-h-11 bg-active hover:bg-border')} onClick={passkey} disabled={!!busy}>
                    <PasskeyIcon />
                    {busy === 'passkey' ? 'Waiting for your passkey…' : 'Sign in with a passkey'}
                  </Button>
                  {usedPasskeyHere() ? (
                    <span className="text-center text-[13px] text-muted-foreground">You used a passkey on this device last time.</span>
                  ) : null}
                </div>
              ) : null}
              {canLink ? (
                <Button type="button" variant="ghost" className={cn(big, 'min-h-11 bg-active hover:bg-border')} onClick={switchTo('link')} disabled={!!busy}>
                  <MailIcon />
                  Email me a link
                </Button>
              ) : null}
              {canGithub ? (
                <Button type="button" variant="ghost" className={cn(big, 'min-h-11 border border-input hover:bg-inner')} onClick={github} disabled={!!busy}>
                  <GitIcon />
                  {busy === 'github' ? 'Going to GitHub…' : 'Continue with GitHub'}
                </Button>
              ) : null}
            </>
          ) : null}
          <div className="flex flex-wrap items-center justify-end gap-3 border-t border-divider pt-4">
            <button type="button" className={linkButton} onClick={switchTo(mode === 'password' ? 'token' : 'password')}>
              {mode === 'password' ? 'Use the admin token' : 'Use a password'}
            </button>
          </div>
        </form>
      </AuthLayout>
    )
  }

  return (
    <AuthLayout logo footer={footer}>
      <form onSubmit={emailLink} className="flex flex-col gap-5" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">Sign in to Floor</h1>
          <p className="m-0 text-[14px] text-subtle">We'll email you a link that works once, for 15 minutes.</p>
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="signin-email">Work email</Label>
          <Input
            id="signin-email"
            type="email"
            autoComplete="email"
            placeholder="you@company.com"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            className="h-11 rounded-[16px] bg-inner text-[15px]"
            autoFocus
          />
        </div>
        {alert}
        {remembered}
        <Button type="submit" className={cn(big, 'min-h-12')} disabled={!!busy}>
          <MailIcon />
          {busy === 'link' ? 'Sending…' : 'Email me a link'}
        </Button>
        <div className="flex flex-wrap items-center justify-end gap-3 border-t border-divider pt-4">
          <button type="button" className={linkButton} onClick={switchTo('password')}>
            Use a password
          </button>
        </div>
      </form>
    </AuthLayout>
  )
}
