import { useState } from 'react'
import type * as React from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router'

import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/input'
import { ApiError, api, errorMessage } from '@/lib/api'
import { useAuth } from '@/lib/auth'

/** City-grid illustration from the approved sign-in design. */
function GridArt() {
  return (
    <svg
      viewBox="0 0 720 900"
      preserveAspectRatio="xMidYMid slice"
      aria-hidden="true"
      className="absolute inset-0 size-full"
    >
      <g fill="none" stroke="#14202E" strokeWidth="1">
        <path d="M0 150H720M0 300H720M0 450H720M0 600H720M0 750H720M120 0V900M240 0V900M360 0V900M480 0V900M600 0V900" />
      </g>
      <g fill="#0B1424">
        <rect x="132" y="162" width="96" height="126" rx="8" />
        <rect x="252" y="312" width="96" height="126" rx="8" />
        <rect x="372" y="162" width="96" height="126" rx="8" />
        <rect x="492" y="462" width="96" height="126" rx="8" />
        <rect x="132" y="612" width="96" height="126" rx="8" />
        <rect x="372" y="612" width="96" height="126" rx="8" />
      </g>
      <g fill="none" stroke="#0E92AE" strokeWidth="2" strokeLinecap="round" opacity="0.7">
        <path d="M0 450H360V300H720" />
        <path d="M240 900V600H480V150" />
      </g>
      <g fill="#1AA8C6">
        <circle cx="360" cy="450" r="5" />
        <circle cx="360" cy="300" r="5" />
        <circle cx="240" cy="600" r="5" />
        <circle cx="480" cy="600" r="5" />
        <circle cx="480" cy="150" r="5" />
      </g>
    </svg>
  )
}

export function Login() {
  const { token, signIn } = useAuth()
  const navigate = useNavigate()
  const location = useLocation()
  const [value, setValue] = useState('')
  const [show, setShow] = useState(false)
  const [remember, setRemember] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const from = (location.state as { from?: string } | null)?.from ?? '/'
  if (token) return <Navigate to={from} replace />

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    const candidate = value.trim()
    if (!candidate) {
      setError('Paste the admin token.')
      return
    }
    setBusy(true)
    setError(null)
    try {
      await api.verifyToken(candidate)
      signIn(candidate, remember)
      navigate(from, { replace: true })
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 401
          ? "That token isn't valid for this floord."
          : errorMessage(err),
      )
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="flex min-h-screen bg-white">
      <section
        aria-label="Floor"
        className="relative hidden w-1/2 flex-col justify-between gap-8 overflow-hidden bg-navy px-14 py-12 text-[#E5EAEE] lg:flex"
      >
        <GridArt />
        <div className="relative">
          <span className="text-xl font-extrabold tracking-[0.18em]">
            <span className="text-brand-light">IN</span>
            <span className="text-white">LIGHTS</span>
          </span>
        </div>
        <div className="relative flex max-w-[440px] flex-col gap-4">
          <span className="self-start rounded-full border border-white/16 bg-white/8 px-3 py-1 text-[13px] font-semibold">
            Floor console
          </span>
          <p className="m-0 text-[32px] leading-[1.2] font-extrabold text-white">
            One platform under every InLights product.
          </p>
          <p className="m-0 text-[#A7B0B7]">
            Projects, devices, messaging, video and data for Smart Access Control, Smart Traffic,
            Street Lights and what comes next.
          </p>
        </div>
        <div className="relative text-[13px] text-[#A7B0B7]">
          Floor · the InLights platform
        </div>
      </section>

      <section
        aria-labelledby="login-title"
        className="flex flex-1 items-center justify-center px-6 py-12 sm:px-14"
      >
        <form onSubmit={submit} className="flex w-full max-w-[400px] flex-col gap-[18px]" noValidate>
          <div className="flex flex-col gap-1.5">
            <h1 id="login-title" className="m-0 text-[28px] font-extrabold tracking-[-0.01em]">
              Sign in to Floor
            </h1>
            <p className="m-0 text-subtle">
              Use the admin token from floord's configuration (
              <span className="font-mono text-[13px]">security.admin_token</span>).
            </p>
          </div>

          <div className="flex flex-col gap-1.5">
            <Label htmlFor="login-token">Admin token</Label>
            <div className="flex overflow-hidden rounded-sm border border-input focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring">
              <input
                id="login-token"
                type={show ? 'text' : 'password'}
                autoComplete="current-password"
                value={value}
                onChange={(e) => setValue(e.target.value)}
                className="min-h-11 min-w-0 flex-1 border-0 px-3 py-2.5 font-mono text-[15px] text-heading outline-none"
                aria-invalid={!!error}
                aria-describedby={error ? 'login-error' : undefined}
                autoFocus
              />
              <button
                type="button"
                onClick={() => setShow((s) => !s)}
                className="min-w-16 cursor-pointer border-0 border-l border-border bg-background font-semibold text-foreground"
              >
                {show ? 'Hide' : 'Show'}
              </button>
            </div>
            {error ? (
              <p id="login-error" className="m-0 text-[13px] text-destructive" role="alert">
                {error}
              </p>
            ) : null}
          </div>

          <label className="flex cursor-pointer items-center gap-2.5 text-foreground">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
              className="m-0 size-[18px] accent-primary"
            />
            Keep me signed in on this device
          </label>

          <Button type="submit" size="lg" disabled={busy}>
            {busy ? 'Checking…' : 'Sign in'}
          </Button>

          <p className="m-0 border-t border-divider pt-4 text-[13px] text-muted-foreground">
            InLights accounts with single sign-on replace the admin token when Identity ships
            (Phase 1).
          </p>
        </form>
      </section>
    </div>
  )
}
