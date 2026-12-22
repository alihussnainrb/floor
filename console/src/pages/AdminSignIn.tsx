import { useQuery } from '@tanstack/react-query'
import QRCode from 'qrcode'
import { useEffect, useState } from 'react'
import type * as React from 'react'
import { Link, Navigate, useLocation, useNavigate } from 'react-router'

import { AuthLayout, PasswordInput } from '@/components/AuthLayout'
import { Button } from '@/components/ui/button'
import { Input, Label } from '@/components/ui/input'
import { type AdminNext, type AdminSignedIn, api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { paths } from '@/lib/paths'
import { adminSignInWithPasskey, passkeyError, passkeysSupported } from '@/lib/passkeys'

const MIN_PASSWORD = 10
const big = 'w-full gap-3 rounded-xl text-[15px] min-h-12'
const title = 'm-0 text-[22px] font-medium tracking-[-0.01em]'
const lead = 'm-0 text-[14px] text-subtle'
const footer = <span>For Floor's super users. Customers sign in to the console.</span>

function Alert({ error }: { error: string | null }) {
  if (!error) return null
  return (
    <p className="m-0 text-[14px] text-destructive" role="alert">
      {error}
    </p>
  )
}

/** Where to go once signed in: the admin page that sent them here, or the Overview. */
function useDone() {
  const { signIn } = useAuth()
  const navigate = useNavigate()
  const location = useLocation()
  const from = (location.state as { from?: string } | null)?.from
  return (token: string) => {
    // The session lives in this tab only: an admin panel session is never kept.
    signIn(token, false)
    navigate(from?.startsWith(paths.admin) && from !== paths.adminSignIn ? from : paths.admin, { replace: true })
  }
}

/**
 * The admin panel's sign-in, for super users: email and password, then the code from an
 * authenticator app (set one up the first time), or a passkey, which counts as both.
 */
export function AdminSignIn() {
  const { token, signOut } = useAuth()
  // A session from this tab that hasn't finished signing in picks up where it stopped.
  const resumable = token?.startsWith('fsu_') ? token : null
  const resume = useQuery({
    queryKey: ['admin-me', resumable],
    queryFn: () => api.adminMe(resumable ?? undefined),
    enabled: !!resumable,
    retry: false,
  })
  const [pending, setPending] = useState<{ token: string; next: AdminNext } | null>(null)
  const done = useDone()
  const current = pending ?? (resumable && resume.data ? { token: resumable, next: resume.data.next } : null)

  const started = (r: AdminSignedIn) => (r.next === 'done' ? done(r.token) : setPending({ token: r.token, next: r.next }))

  function restart() {
    // Picked up from this tab: that session goes, or it would be picked up again.
    if (!pending) signOut()
    setPending(null)
  }

  if (resumable && resume.isPending) return null
  // Signed in already: nothing to finish.
  if (current?.next === 'done') return <Navigate to={paths.admin} replace />
  if (!current) return <PasswordStep onStarted={started} />
  return <NextStep token={current.token} next={current.next} onDone={done} onRestart={restart} />
}

/** What's left after the password: a code, a passkey, or setting an authenticator app up. */
function NextStep({ token, next, onDone, onRestart }: { token: string; next: AdminNext; onDone: (token: string) => void; onRestart: () => void }) {
  if (next === 'totp') return <CodeStep token={token} onDone={() => onDone(token)} onRestart={onRestart} />
  if (next === 'passkey') return <PasskeyStep onDone={onDone} onRestart={onRestart} />
  return <SetupStep token={token} onDone={() => onDone(token)} />
}

function PasswordStep({ onStarted }: { onStarted: (r: AdminSignedIn) => void }) {
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState<'password' | 'passkey' | null>(null)
  const [error, setError] = useState<string | null>(null)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!email.trim() || !password) {
      setError('Enter your email and password.')
      return
    }
    setBusy('password')
    setError(null)
    try {
      onStarted(await api.adminSignIn(email.trim(), password))
    } catch (err) {
      setError(errorMessage(err) === 'unauthorized' ? "That email and password don't match a super user." : errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  async function passkey() {
    setBusy('passkey')
    setError(null)
    try {
      onStarted(await adminSignInWithPasskey())
    } catch (err) {
      setError(passkeyError(err) ?? errorMessage(err))
    } finally {
      setBusy(null)
    }
  }

  return (
    <AuthLayout logo footer={footer}>
      <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>Sign in to the admin panel</h1>
          <p className={lead}>With your super user account: a password and your authenticator app, or a passkey.</p>
        </div>
        {passkeysSupported() ? (
          <Button type="button" variant="secondary" className={big} onClick={passkey} disabled={!!busy}>
            {busy === 'passkey' ? 'Waiting for your passkey…' : 'Sign in with a passkey'}
          </Button>
        ) : null}
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="admin-email">Email</Label>
          <Input
            id="admin-email"
            type="email"
            autoComplete="username"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            className="h-11 rounded-xl bg-inner text-[15px]"
            autoFocus
          />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="admin-password">Password</Label>
          <PasswordInput id="admin-password" value={password} onChange={setPassword} autoComplete="current-password" />
        </div>
        <Alert error={error} />
        <Button type="submit" className={big} disabled={!!busy}>
          {busy === 'password' ? 'Checking…' : 'Continue'}
        </Button>
        <p className="m-0 border-t border-divider pt-4 text-[13px] text-subtle">
          Locked out? Another super user can reset your sign-in, or run{' '}
          <code className="font-mono text-[12px] text-foreground">sudo floor-superuser &lt;your email&gt;</code> on Floor's server. Break-glass:{' '}
          <Link to="/login" className="font-medium text-brand hover:text-primary-hover">
            the admin token
          </Link>
          .
        </p>
      </form>
    </AuthLayout>
  )
}

function CodeInput({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor="admin-code">6-digit code</Label>
      <Input
        id="admin-code"
        inputMode="numeric"
        autoComplete="one-time-code"
        placeholder="123 456"
        maxLength={7}
        value={value}
        onChange={(e) => onChange(e.target.value.replace(/[^\d ]/g, ''))}
        className="h-11 rounded-xl bg-inner font-mono text-[18px] tracking-[0.25em]"
        autoFocus
      />
    </div>
  )
}

function CodeStep({ token, onDone, onRestart }: { token: string; onDone: () => void; onRestart: () => void }) {
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.adminTotp(code, token)
      onDone()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <AuthLayout logo footer={footer}>
      <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>Enter your code</h1>
          <p className={lead}>Open your authenticator app and enter the code it shows for Floor admin.</p>
        </div>
        <CodeInput value={code} onChange={setCode} />
        <Alert error={error} />
        <Button type="submit" className={big} disabled={busy || code.replace(/\s/g, '').length !== 6}>
          {busy ? 'Checking…' : 'Sign in'}
        </Button>
        <div className="flex justify-end border-t border-divider pt-4">
          <button
            type="button"
            className="cursor-pointer border-0 bg-transparent p-0 text-[14px] font-medium text-brand hover:text-primary-hover"
            onClick={onRestart}
          >
            Use another account
          </button>
        </div>
      </form>
    </AuthLayout>
  )
}

/** An account with a passkey and no authenticator app: the passkey is the second factor. */
function PasskeyStep({ onDone, onRestart }: { onDone: (token: string) => void; onRestart: () => void }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const supported = passkeysSupported()

  async function use() {
    setBusy(true)
    setError(null)
    try {
      onDone((await adminSignInWithPasskey()).token)
    } catch (err) {
      setError(passkeyError(err) ?? errorMessage(err))
      setBusy(false)
    }
  }

  return (
    <AuthLayout logo footer={footer}>
      <div className="flex flex-col gap-5">
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>Use your passkey</h1>
          <p className={lead}>
            {supported
              ? 'Your password is right. This account has a passkey, so finish with it.'
              : "Your password is right. This account has a passkey, and this browser can't use passkeys: open the admin panel in one that can."}
          </p>
        </div>
        <Alert error={error} />
        {supported ? (
          <Button type="button" className={big} onClick={use} disabled={busy} autoFocus>
            {busy ? 'Waiting for your passkey…' : 'Continue with your passkey'}
          </Button>
        ) : null}
        <div className="flex flex-col gap-3 border-t border-divider pt-4">
          <p className="m-0 text-[13px] text-subtle">
            Lost it? Another super user can reset your sign-in under Super users. On Floor's server, run{' '}
            <code className="font-mono text-[12px] text-foreground">sudo floor-superuser &lt;your email&gt; --forget-authenticator</code>.
          </p>
          <button
            type="button"
            className="cursor-pointer self-end border-0 bg-transparent p-0 text-[14px] font-medium text-brand hover:text-primary-hover"
            onClick={onRestart}
          >
            Use another account
          </button>
        </div>
      </div>
    </AuthLayout>
  )
}

/** The first sign-in (or after a reset): add Floor to an authenticator app, then prove it with a code. */
function SetupStep({ token, onDone }: { token: string; onDone: () => void }) {
  const setup = useQuery({
    queryKey: ['admin-totp-setup', token],
    queryFn: () => api.adminTotpSetup(token),
    retry: false,
    staleTime: Infinity,
    gcTime: 0,
  })
  const [qr, setQr] = useState<string | null>(null)
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!setup.data) return
    QRCode.toDataURL(setup.data.uri, { margin: 1, width: 192 })
      .then(setQr)
      .catch(() => setQr(null))
  }, [setup.data])

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.adminTotpConfirm(code, token)
      onDone()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  const grouped = setup.data?.secret.match(/.{1,4}/g)?.join(' ')
  return (
    <AuthLayout logo footer={footer}>
      <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>Set up your authenticator app</h1>
          <p className={lead}>
            The admin panel asks for a code from an app like 1Password, Google Authenticator or Authy each time you sign in. Scan this with the app, then enter
            the code it shows.
          </p>
        </div>
        {setup.isError ? <Alert error={errorMessage(setup.error)} /> : null}
        {setup.data ? (
          <div className="flex items-center gap-4 rounded-xl border border-border bg-inner p-4">
            {qr ? <img src={qr} alt="QR code for your authenticator app" className="size-32 shrink-0 rounded-md bg-white p-1" /> : null}
            <div className="flex min-w-0 flex-col gap-1">
              <span className="text-[13px] text-subtle">Can't scan? Enter this key:</span>
              <code data-agent-secret className="font-mono text-[14px] break-all text-foreground">
                {grouped}
              </code>
            </div>
          </div>
        ) : null}
        <CodeInput value={code} onChange={setCode} />
        <Alert error={error} />
        <Button type="submit" className={big} disabled={busy || !setup.data || code.replace(/\s/g, '').length !== 6}>
          {busy ? 'Checking…' : 'Turn it on and sign in'}
        </Button>
      </form>
    </AuthLayout>
  )
}

/** Opened from a super user's invite or reset link: a new password, then the authenticator app. */
export function AdminWelcome() {
  const { hash } = useLocation()
  const linkToken = hash.length > 1 ? decodeURIComponent(hash.slice(1)) : ''
  const info = useQuery({ queryKey: ['admin-link', linkToken], queryFn: () => api.adminLinkInfo(linkToken), retry: false, enabled: !!linkToken })
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState<AdminSignedIn | null>(null)
  const done = useDone()
  const navigate = useNavigate()

  if (pending) {
    // The link is used up, so starting over is the sign-in page.
    return <NextStep token={pending.token} next={pending.next} onDone={done} onRestart={() => navigate(paths.adminSignIn, { replace: true })} />
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (password.length < MIN_PASSWORD) return setError(`Use at least ${MIN_PASSWORD} characters.`)
    if (password !== confirm) return setError("The passwords don't match.")
    setBusy(true)
    setError(null)
    try {
      setPending(await api.adminRedeemLink(linkToken, password))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  if (!linkToken || info.isError) {
    return (
      <AuthLayout logo footer={footer}>
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>This link doesn't work</h1>
          <p className={lead}>{info.isError ? errorMessage(info.error) : 'The link is missing its key.'}</p>
        </div>
      </AuthLayout>
    )
  }
  if (!info.data) return null
  return (
    <AuthLayout logo footer={footer}>
      <form onSubmit={submit} className="flex flex-col gap-5" noValidate>
        <div className="flex flex-col gap-1.5">
          <h1 className={title}>{info.data.kind === 'invite' ? `Welcome, ${info.data.name}` : 'Choose a new password'}</h1>
          <p className={lead}>
            {info.data.kind === 'invite' ? 'You were added as a super user of this Floor. ' : ''}
            Choose a password for <span className="font-medium text-foreground">{info.data.email}</span>. Next is your authenticator app or passkey.
          </p>
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="admin-new-password">Password</Label>
          <PasswordInput id="admin-new-password" value={password} onChange={setPassword} autoComplete="new-password" />
        </div>
        <div className="flex flex-col gap-1.5">
          <Label htmlFor="admin-confirm-password">The same password again</Label>
          <PasswordInput id="admin-confirm-password" value={confirm} onChange={setConfirm} autoComplete="new-password" />
        </div>
        <Alert error={error} />
        <Button type="submit" className={big} disabled={busy}>
          {busy ? 'Saving…' : 'Continue'}
        </Button>
      </form>
    </AuthLayout>
  )
}
