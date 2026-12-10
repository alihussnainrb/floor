import { CheckIcon, TerminalIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import type * as React from 'react'
import { Link, useSearchParams } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Field, Input } from '@/components/ui/input'
import { api, type CliLogin, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMe } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

/** As typed: letters only, upper case, shown as BKQT-MWZR. */
function tidy(raw: string) {
  const letters = raw.replace(/[^a-z]/gi, '').toUpperCase().slice(0, 8)
  return letters.length > 4 ? `${letters.slice(0, 4)}-${letters.slice(4)}` : letters
}

/**
 * Approving a `floor login`: the CLI opens this page with its code in the link (or the person
 * types the code its terminal shows). Opening the link only looks the sign-in up: it takes a
 * click on "Sign it in", with the code and machine in front of the person, to approve it.
 */
export function CliApprove() {
  const me = useMe()
  const email = me.data?.kind === 'user' ? me.data.user.email : null
  const [params] = useSearchParams()
  const [code, setCode] = useState(() => tidy(params.get('code') ?? ''))
  const [found, setFound] = useState<CliLogin | null>(null)
  const [answer, setAnswer] = useState<'approved' | 'denied' | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function lookUp(value: string) {
    if (value.replace('-', '').length !== 8) {
      setError('Enter all 8 letters of the code your terminal shows.')
      return
    }
    setBusy(true)
    setError(null)
    try {
      setFound(await api.cliLoginInfo(value))
    } catch (err) {
      setError(errorMessage(err))
    } finally {
      setBusy(false)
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
    <>
      <PageHeader title="Sign in the floor CLI" description="Approve a floor login you started in a terminal." />
      <Card className="flex max-w-[560px] flex-col gap-5 p-6">
        {answer === 'approved' ? (
          <div className="flex flex-col gap-3">
            <span className="flex size-10 items-center justify-center rounded-full bg-success-bg text-success">
              <CheckIcon className="size-5" aria-hidden="true" />
            </span>
            <h2 className="m-0 text-lg font-medium text-heading">The CLI on {found?.host} is signed in</h2>
            <p className="m-0 text-subtle">
              Go back to your terminal. Its token is listed under{' '}
              <Link to={paths.tokens} className="font-medium text-primary">
                Tokens
              </Link>
              , where you can revoke it.
            </p>
          </div>
        ) : answer === 'denied' ? (
          <div className="flex flex-col gap-3">
            <h2 className="m-0 text-lg font-medium text-heading">Turned down</h2>
            <p className="m-0 text-subtle">That CLI gets nothing. If it was you after all, run floor login again.</p>
          </div>
        ) : found ? (
          <div className="flex flex-col gap-4">
            <div className="flex items-start gap-3">
              <span className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-muted text-heading">
                <TerminalIcon className="size-5" aria-hidden="true" />
              </span>
              <div className="flex min-w-0 flex-col gap-0.5">
                <h2 className="m-0 text-lg font-medium [overflow-wrap:anywhere] text-heading">floor login on {found.host}</h2>
                <span className="text-[14px] text-subtle">
                  Code <span className="font-mono text-heading">{found.user_code}</span> · started {formatWhen(found.created_at)}
                </span>
              </div>
            </div>
            <Alert tone="warning">
              Only sign it in if you ran floor login yourself just now and your terminal shows this code. It gets a
              token that can do what you can{email ? ` as ${email}` : ''}.
            </Alert>
            {error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {error}
              </p>
            ) : null}
            <div className="flex flex-wrap gap-2.5">
              <Button onClick={() => answerIt(true)} disabled={busy}>
                {busy ? 'One moment…' : 'Sign it in'}
              </Button>
              <Button variant="secondary" onClick={() => answerIt(false)} disabled={busy}>
                Turn it down
              </Button>
            </div>
          </div>
        ) : (
          <form onSubmit={look} className="flex flex-col gap-4" noValidate>
            <Field
              label="Code from your terminal"
              htmlFor="cli-code"
              hint="Eight letters, such as BKQT-MWZR."
              error={error}
            >
              <Input
                id="cli-code"
                value={code}
                onChange={(e) => setCode(tidy(e.target.value))}
                autoFocus
                autoComplete="off"
                spellCheck={false}
                placeholder="XXXX-XXXX"
                className="font-mono text-[18px] tracking-[0.12em] uppercase"
              />
            </Field>
            <Button type="submit" disabled={busy} className="self-start">
              {busy ? 'Looking…' : 'Continue'}
            </Button>
          </form>
        )}
      </Card>
    </>
  )
}
