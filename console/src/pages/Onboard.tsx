import { useQuery, useQueryClient } from '@tanstack/react-query'
import { CheckIcon, FingerprintIcon, GitBranchIcon, MailIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type * as React from 'react'
import { Link, Navigate, useNavigate } from 'react-router'

import { FloorLogo } from '@/components/brand/FloorLogo'
import { Button } from '@/components/ui/button'
import { Field, Input } from '@/components/ui/input'
import { api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { PROJECT_COLORS, projectColor } from '@/lib/colors'
import { addPasskey, deviceName, passkeyError, passkeysSupported } from '@/lib/passkeys'
import { paths } from '@/lib/paths'
import { keys, useMe } from '@/lib/queries'
import { cn, timeZoneName } from '@/lib/utils'
import { slugError } from '@/lib/validate'

/** "Kestrel Water" → "kestrel-water". */
function suggestSlug(name: string) {
  return name
    .toLowerCase()
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 32)
}

/** The link from the approval email: `/onboard#token=…` (the fragment never reaches a server). */
function readToken(): string | null {
  const h = new URLSearchParams(window.location.hash.slice(1))
  return h.get('token')
}

/** Where the company from their request waits for the team step (it outlives a reload). */
const COMPANY = 'floor.onboard.company'

const STEPS = ['Sign-in', 'Your team', 'First project'] as const

/**
 * Onboarding for someone a super admin approved for early access: the email's link signs them in, then
 * they pick how to sign in next time, name their team and make a first project.
 */
export function Onboard() {
  const { token, signIn } = useAuth()
  const [linkToken] = useState(readToken)
  const [linkError, setLinkError] = useState<string | null>(null)
  const [redeemed, setRedeemed] = useState(false)
  const started = useRef(false)

  // Trade the link for a session once, on arrival, and take it out of the address.
  useEffect(() => {
    if (window.location.hash) window.history.replaceState(window.history.state, '', window.location.pathname)
    if (started.current || !linkToken) return
    started.current = true
    // The company they gave when they asked is their team's likely name. The link says it only
    // until it's used.
    const redeem = () => api.onboardRedeem(linkToken, true)
    const about = api.onboardInfo(linkToken).then((i) => i.company && sessionStorage.setItem(COMPANY, i.company))
    about.then(redeem, redeem).then(
      (res) => {
        signIn(res.token, true)
        setRedeemed(true)
      },
      (err) => setLinkError(errorMessage(err)),
    )
  }, [linkToken, signIn])

  if (linkError) {
    return (
      <Shell>
        <div className="flex flex-col gap-3">
          <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">This link doesn't work</h1>
          <p className="m-0 text-subtle">{linkError}</p>
          <Link to="/login" className="font-medium text-brand">
            Go to sign-in
          </Link>
        </div>
      </Shell>
    )
  }
  // Someone already signed in here opened a link: wait for it, then it's the link's account.
  if (!token || (linkToken && !redeemed && !linkError)) {
    if (linkToken && !linkError) {
      return (
        <Shell>
          <p className="m-0 text-muted-foreground">Checking your link…</p>
        </Shell>
      )
    }
    return <Navigate to="/login" replace state={{ from: paths.onboard }} />
  }
  return <Steps />
}

function Steps() {
  const me = useMe()
  const user = me.data?.kind === 'user' ? me.data.user : null
  const [step, setStep] = useState<number | null>(null)
  const navigate = useNavigate()

  if (me.isPending) {
    return (
      <Shell>
        <p className="m-0 text-muted-foreground">One moment…</p>
      </Shell>
    )
  }
  // Super admins have nothing to set up.
  if (!user || !user.customer) return <Navigate to={paths.home} replace />
  const signInSet = user.passkeys > 0 || user.github !== null
  // Someone invited into a team only picks how they'll sign in; the team and its projects are there.
  if (user.org && step === null) {
    if (signInSet) return <Navigate to={paths.home} replace />
    return (
      <Shell email={user.email}>
        <SignInStep
          email={user.email}
          heading={`Welcome to ${user.org.name}`}
          onDone={() => void navigate(paths.home, { replace: true })}
        />
      </Shell>
    )
  }
  const at = step ?? (signInSet ? 1 : 0)

  return (
    <Shell email={user.email} step={at}>
      {at === 0 ? (
        <SignInStep email={user.email} onDone={() => setStep(1)} />
      ) : at === 1 ? (
        <TeamStep name={user.name} onDone={() => setStep(2)} />
      ) : (
        <ProjectStep team={user.org?.name ?? 'Your team'} />
      )}
    </Shell>
  )
}

function Shell({ children, email, step }: { children: React.ReactNode; email?: string; step?: number }) {
  return (
    <div className="flex min-h-screen flex-col items-center gap-8 px-4 py-10">
      <div className="flex w-full max-w-[560px] items-center justify-between gap-3">
        <FloorLogo height={26} />
        {email ? <span className="truncate text-[14px] text-subtle">{email}</span> : null}
      </div>
      {step !== undefined ? (
        <ol aria-label="Steps" className="m-0 flex w-full max-w-[560px] list-none flex-wrap gap-x-5 gap-y-2 p-0">
          {STEPS.map((s, i) => {
            const done = i < step
            const on = i === step
            return (
              <li
                key={s}
                aria-current={on ? 'step' : undefined}
                className={cn('flex items-center gap-2 text-[14px] font-medium', on || done ? 'text-heading' : 'text-muted-foreground')}
              >
                <span
                  aria-hidden="true"
                  className={cn(
                    'flex size-6 items-center justify-center rounded-full text-[12px]',
                    done ? 'bg-primary text-primary-foreground' : on ? 'bg-heading text-background' : 'border border-border bg-card',
                  )}
                >
                  {done ? <CheckIcon className="size-3.5" /> : i + 1}
                </span>
                {s}
                {done ? <span className="sr-only">(done)</span> : null}
              </li>
            )
          })}
        </ol>
      ) : null}
      <div className="flex w-full max-w-[560px] flex-col gap-5 rounded-xl border border-border bg-card p-7">{children}</div>
    </div>
  )
}

function Heading({ title, body }: { title: string; body: string }) {
  return (
    <div className="flex flex-col gap-1.5">
      <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">{title}</h1>
      <p className="m-0 text-subtle">{body}</p>
    </div>
  )
}

type Way = 'passkey' | 'github' | 'email'

function SignInStep({ email, heading, onDone }: { email: string; heading?: string; onDone: () => void }) {
  const qc = useQueryClient()
  const methods = useQuery({ queryKey: ['sign-in-methods'], queryFn: api.signInMethods, staleTime: 60_000 })
  const canPasskey = passkeysSupported() && methods.data?.passkey !== false
  const [way, setWay] = useState<Way | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const chosen = way ?? (canPasskey ? 'passkey' : methods.data?.email_link ? 'email' : null)

  const ways: { id: Way; icon: typeof MailIcon; title: string; body: string; show: boolean }[] = [
    {
      id: 'passkey',
      icon: FingerprintIcon,
      title: 'A passkey on this device',
      body: 'Face, fingerprint or your device PIN. Recommended.',
      show: canPasskey,
    },
    {
      id: 'github',
      icon: GitBranchIcon,
      title: 'GitHub',
      body: `Works when ${email} is a verified email on your GitHub account.`,
      show: methods.data?.github === true,
    },
    {
      id: 'email',
      icon: MailIcon,
      title: 'A link by email each time',
      body: `To ${email}, valid for 15 minutes.`,
      show: methods.data?.email_link === true,
    },
  ]

  async function next() {
    setError(null)
    if (chosen !== 'passkey') return onDone()
    setBusy(true)
    try {
      await addPasskey(deviceName())
      await qc.invalidateQueries({ queryKey: keys.me })
      onDone()
    } catch (err) {
      setError(passkeyError(err) ?? errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <Heading
        title={heading ?? 'How will you sign in?'}
        body={
          heading
            ? 'Pick how you’ll sign in to Floor. It has no passwords; you can add other ways later.'
            : 'Floor has no passwords. Pick one now; you can add the others later.'
        }
      />
      <div role="radiogroup" aria-label="Sign in with" className="flex flex-col gap-2.5">
        {ways
          .filter((w) => w.show)
          .map((w) => {
            const on = chosen === w.id
            return (
              <button
                key={w.id}
                type="button"
                role="radio"
                aria-checked={on}
                onClick={() => setWay(w.id)}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-[12px] border bg-card p-3.5 text-left',
                  on ? 'border-primary ring-1 ring-primary' : 'border-border hover:bg-muted',
                )}
              >
                <w.icon className="mt-0.5 size-5 shrink-0 text-heading" aria-hidden="true" />
                <span className="flex flex-col gap-0.5">
                  <span className="font-medium text-heading">{w.title}</span>
                  <span className="text-[14px] text-subtle">{w.body}</span>
                </span>
              </button>
            )
          })}
      </div>
      {error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {error}
        </p>
      ) : null}
      <Button size="lg" onClick={next} disabled={busy || !chosen}>
        {busy ? 'Waiting for your device…' : chosen === 'passkey' ? 'Make a passkey' : 'Continue'}
      </Button>
      {chosen === 'passkey' ? (
        <button
          type="button"
          onClick={onDone}
          className="cursor-pointer self-center border-0 bg-transparent p-1 text-[14px] font-medium text-subtle hover:text-heading"
        >
          Not now: add one later from Passkeys and sign-in
        </button>
      ) : null}
    </>
  )
}

function TeamStep({ name: yourName, onDone }: { name: string; onDone: () => void }) {
  const qc = useQueryClient()
  const [name, setName] = useState(() => sessionStorage.getItem(COMPANY) ?? '')
  const [slug, setSlug] = useState<string | null>(null)
  const [you, setYou] = useState(yourName)
  const [touched, setTouched] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const shown = slug ?? suggestSlug(name)
  const problems = {
    name: name.trim() ? null : 'Give your team a name.',
    slug: slugError(shown),
    you: you.trim() ? null : 'Your name, as your team will see it.',
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (Object.values(problems).some(Boolean)) return
    setBusy(true)
    setError(null)
    try {
      await api.createTeam({ name: name.trim(), slug: shown, your_name: you.trim() })
      sessionStorage.removeItem(COMPANY)
      await qc.invalidateQueries({ queryKey: keys.me })
      onDone()
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  const show = (k: keyof typeof problems) => (touched ? problems[k] : null)
  return (
    <form onSubmit={submit} noValidate className="flex flex-col gap-5">
      <Heading
        title="Name your team"
        body="Your projects live in a team. Name it after your company, or after yourself."
      />
      <Field label="Team name" htmlFor="ob-team" error={show('name')}>
        <Input id="ob-team" value={name} onChange={(e) => setName(e.target.value)} autoFocus className="min-h-11 text-[15px]" />
      </Field>
      <Field label="Team address" htmlFor="ob-slug" error={show('slug')} hint="Lowercase letters, numbers and dashes. It can't change later.">
        <Input
          id="ob-slug"
          value={shown}
          onChange={(e) => setSlug(e.target.value.toLowerCase())}
          className="min-h-11 font-mono text-[15px]"
        />
      </Field>
      <Field label="Your name" htmlFor="ob-you" error={show('you')}>
        <Input id="ob-you" value={you} onChange={(e) => setYou(e.target.value)} autoComplete="name" className="min-h-11 text-[15px]" />
      </Field>
      {error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {error}
        </p>
      ) : null}
      <Button type="submit" size="lg" disabled={busy}>
        {busy ? 'Making it…' : 'Make the team'}
      </Button>
    </form>
  )
}

function ProjectStep({ team }: { team: string }) {
  const qc = useQueryClient()
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [color, setColor] = useState('')
  const [touched, setTouched] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const slug = suggestSlug(name)
  const pick = color || projectColor(slug || 'new')
  const problem = !name.trim() ? 'Give it a name.' : slugError(slug) ? 'Use at least two letters or numbers, starting with a letter.' : null

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (problem) return
    setBusy(true)
    setError(null)
    try {
      const project = await api.createProject({ slug, name: name.trim(), hostnames: [] })
      // Set once the project exists; failing it only leaves the defaults.
      await api.updateProject(project.slug, { color: pick, timezone: timeZoneName() }).catch(() => {})
      await qc.invalidateQueries({ queryKey: keys.projects })
      navigate(paths.project(project.slug), { replace: true })
    } catch (err) {
      setError(errorMessage(err))
      setBusy(false)
    }
  }

  return (
    <form onSubmit={submit} noValidate className="flex flex-col gap-5">
      <Heading
        title="Your first project"
        body={`A project is one product: its devices, database, backend and app. ${team} can have several.`}
      />
      <Field label="Project name" htmlFor="ob-project" error={touched ? problem : null}>
        <Input id="ob-project" value={name} onChange={(e) => setName(e.target.value)} autoFocus className="min-h-11 text-[15px]" />
      </Field>
      <div className="flex flex-col gap-2">
        <span id="ob-color" className="text-[14px] font-medium text-heading">
          Colour
        </span>
        <div role="radiogroup" aria-labelledby="ob-color" className="flex flex-wrap gap-2.5">
          {PROJECT_COLORS.map((c) => {
            const on = c.value === pick
            return (
              <button
                key={c.value}
                type="button"
                role="radio"
                aria-checked={on}
                aria-label={c.label}
                onClick={() => setColor(c.value)}
                className={cn('flex size-9 cursor-pointer items-center justify-center rounded-full text-white', on && 'ring-2 ring-offset-2')}
                style={{ background: c.value, ['--tw-ring-color' as string]: c.value }}
              >
                {on ? <CheckIcon className="size-4" aria-hidden="true" /> : null}
              </button>
            )
          })}
        </div>
      </div>
      <p className="m-0 rounded-[12px] bg-background px-3.5 py-3 text-[14px] text-subtle">
        It comes with sign-in for your app's users, storage, key-value, queues and an MQTT address for
        devices. Nothing to set up first.
      </p>
      {error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {error}
        </p>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2.5">
        <Button variant="secondary" type="button" onClick={() => navigate(paths.home, { replace: true })}>
          Skip for now
        </Button>
        <Button type="submit" disabled={busy}>
          {busy ? 'Making it…' : 'Make the project'}
        </Button>
      </div>
    </form>
  )
}
