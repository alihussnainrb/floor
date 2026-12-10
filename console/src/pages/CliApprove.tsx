import { CheckIcon, KeyRoundIcon, MonitorIcon, ShieldCheckIcon, TerminalIcon, XIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type * as React from 'react'
import { useSearchParams } from 'react-router'

import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'
import { Button } from '@/components/ui/button'
import { Field, Input } from '@/components/ui/input'
import { api, type CliLogin, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'
import { useMe } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

/** As typed: letters only, upper case, shown as BKQT-MWZR. */
function tidy(raw: string) {
  const letters = raw.replace(/[^a-z]/gi, '').toUpperCase().slice(0, 8)
  return letters.length > 4 ? `${letters.slice(0, 4)}-${letters.slice(4)}` : letters
}

/** What the CLI's token can do, in plain words. */
const ACCESS = [
  { icon: ShieldCheckIcon, text: 'Do what you can do in Floor: manage projects, deploys, data and devices' },
  { icon: KeyRoundIcon, text: 'Lasts 90 days. You can revoke it any time under Tokens' },
]

/**
 * Approving a `floor login`, on a page of its own (no console around it), as GitHub, Vercel and
 * Supabase do it: the CLI opens this page with its code in the link, the person checks the code
 * and machine against the terminal and says yes. Opening the link only looks the sign-in up:
 * nothing is signed in until "Authorize". Without the code in the link, it's typed here.
 */
export function CliApprove() {
  const me = useMe()
  const { signOut } = useAuth()
  const email = me.data?.kind === 'user' ? me.data.user.email : null
  const [params] = useSearchParams()
  const [code, setCode] = useState(() => tidy(params.get('code') ?? ''))
  const [found, setFound] = useState<CliLogin | null>(null)
  const [answer, setAnswer] = useState<'approved' | 'denied' | null>(null)
  const [busy, setBusy] = useState(false)
  const [looking, setLooking] = useState(() => tidy(params.get('code') ?? '').length === 9)
  const [error, setError] = useState<string | null>(null)

  async function lookUp(value: string) {
    if (value.replace('-', '').length !== 8) {
      setError('Enter all 8 letters of the code your terminal shows.')
      return
    }
    setLooking(true)
    setError(null)
    try {
      setFound(await api.cliLoginInfo(value))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setLooking(false)
    }
  }

  function look(e: React.FormEvent) {
    e.preventDefault()
    void lookUp(code)
  }

  // Arrived from the CLI's link: show who asked straight away.
  const opened = useRef(false)
  useEffect(() => {
    if (opened.current || code.replace('-', '').length !== 8) return
    opened.current = true
    void lookUp(code)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  async function answerIt(approve: boolean) {
    if (!found) return
    setBusy(true)
    setError(null)
    try {
      await api.cliLoginAnswer(found.user_code, approve)
      setAnswer(approve ? 'approved' : 'denied')
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="flex min-h-screen flex-col items-center justify-center gap-6 p-4">
      <FloorLogo height={28} />
      <div className="flex w-full max-w-[440px] flex-col gap-6 rounded-[22px] border border-border bg-card p-8">
        {answer === 'approved' ? (
          <Done
            tone="success"
            title="You're signed in"
            text={
              <>
                Return to your terminal: <span className="font-mono text-heading">floor</span> on{' '}
                <span className="font-medium text-heading">{found?.host}</span> is ready. You can close this tab.
              </>
            }
          />
        ) : answer === 'denied' ? (
          <Done
            tone="neutral"
            title="Request denied"
            text="That terminal gets no access. If it was you after all, run floor login again."
          />
        ) : looking ? (
          <p className="m-0 py-10 text-center text-subtle" role="status">
            Looking up your sign-in…
          </p>
        ) : found ? (
          <>
            <div className="flex flex-col items-center gap-4 text-center">
              <div className="flex items-center gap-3 text-muted-foreground" aria-hidden="true">
                <span className="flex size-14 items-center justify-center rounded-2xl border border-border bg-muted text-heading">
                  <TerminalIcon className="size-6" />
                </span>
                <span className="tracking-[0.3em]">···</span>
                <FloorMark size={56} tile />
              </div>
              <div className="flex flex-col gap-1.5">
                <h1 className="m-0 text-[22px] leading-tight font-medium text-heading">Authorize the Floor CLI</h1>
                <p className="m-0 text-[15px] text-subtle [overflow-wrap:anywhere]">
                  <span className="inline-flex items-center gap-1 font-medium text-heading">
                    <MonitorIcon className="size-3.5" aria-hidden="true" />
                    {found.host}
                  </span>{' '}
                  wants to sign in to Floor{email ? ` as ${email}` : ''}.
                </p>
              </div>
            </div>

            <div className="flex flex-col items-center gap-1.5 rounded-xl border border-border bg-muted px-4 py-4">
              <span className="text-[13px] text-subtle">Make sure this code matches your terminal</span>
              <span className="font-mono text-[28px] font-medium tracking-[0.14em] text-heading">{found.user_code}</span>
              <span className="text-[12px] text-muted-foreground">Started {formatWhen(found.created_at)}</span>
            </div>

            <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
              {ACCESS.map(({ icon: Icon, text }) => (
                <li key={text} className="flex items-start gap-2.5 text-[14px] text-subtle">
                  <Icon className="mt-0.5 size-4 shrink-0 text-heading" aria-hidden="true" />
                  {text}
                </li>
              ))}
            </ul>

            {error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {error}
              </p>
            ) : null}

            <div className="flex flex-col gap-2.5">
              <Button size="lg" onClick={() => answerIt(true)} disabled={busy}>
                {busy ? 'One moment…' : 'Authorize'}
              </Button>
              <Button variant="ghost" size="lg" onClick={() => answerIt(false)} disabled={busy}>
                <XIcon className="size-4" aria-hidden="true" />
                Deny
              </Button>
            </div>
            <p className="m-0 text-center text-[13px] text-muted-foreground">
              Only authorize if you just ran <span className="font-mono">floor login</span> yourself.
            </p>
          </>
        ) : (
          <form onSubmit={look} className="flex flex-col gap-5" noValidate>
            <div className="flex flex-col items-center gap-3 text-center">
              <span className="flex size-14 items-center justify-center rounded-2xl border border-border bg-muted text-heading">
                <TerminalIcon className="size-6" aria-hidden="true" />
              </span>
              <h1 className="m-0 text-[22px] leading-tight font-medium text-heading">Sign in the Floor CLI</h1>
              <p className="m-0 text-[15px] text-subtle">Enter the code your terminal shows after you run floor login.</p>
            </div>
            <Field label="Code" htmlFor="cli-code" error={error}>
              <Input
                id="cli-code"
                value={code}
                onChange={(e) => setCode(tidy(e.target.value))}
                autoFocus
                autoComplete="off"
                spellCheck={false}
                placeholder="XXXX-XXXX"
                className="text-center font-mono text-[20px] tracking-[0.14em] uppercase"
              />
            </Field>
            <Button type="submit" size="lg">
              Continue
            </Button>
          </form>
        )}
      </div>
      {email ? (
        <p className="m-0 text-[13px] text-muted-foreground">
          Signed in as <span className="text-foreground">{email}</span>.{' '}
          <button type="button" onClick={signOut} className="font-medium text-primary hover:text-primary-hover">
            Not you?
          </button>
        </p>
      ) : null}
    </main>
  )
}

function Done({ tone, title, text }: { tone: 'success' | 'neutral'; title: string; text: React.ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-4 py-4 text-center">
      <span
        className={
          tone === 'success'
            ? 'flex size-14 items-center justify-center rounded-full bg-success-bg text-success'
            : 'flex size-14 items-center justify-center rounded-full bg-muted text-heading'
        }
      >
        {tone === 'success' ? (
          <CheckIcon className="size-7" aria-hidden="true" />
        ) : (
          <XIcon className="size-7" aria-hidden="true" />
        )}
      </span>
      <h1 className="m-0 text-[22px] leading-tight font-medium text-heading">{title}</h1>
      <p className="m-0 max-w-[340px] text-[15px] text-subtle">{text}</p>
    </div>
  )
}
