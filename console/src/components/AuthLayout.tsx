import { ActivityIcon, CodeXmlIcon, CpuIcon, DatabaseIcon, LockIcon, UploadIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { FloorArt } from '@/components/brand/FloorArt'
import { FloorLogo } from '@/components/brand/FloorLogo'
import { FLOOR_SITE } from '@/lib/floor'
import { useEarlyAccessOn } from '@/lib/queries'

/** What Floor holds, as chips under the panel's words. */
const FEATURES = [
  { label: 'Devices', icon: CpuIcon },
  { label: 'Data', icon: DatabaseIcon },
  { label: 'Realtime', icon: ActivityIcon },
  { label: 'Auth', icon: LockIcon },
  { label: 'Backends', icon: CodeXmlIcon },
  { label: 'Releases', icon: UploadIcon },
]

/**
 * Under the card, what this Floor is. Floor's hosted service points newcomers to early access; a
 * self-hosted Floor says whose it is and who signs in. Nothing until floord has said which.
 */
export function ServerFooter({ lockedOut = false }: { lockedOut?: boolean }) {
  const hosted = useEarlyAccessOn()
  if (hosted === undefined) return null
  if (hosted) {
    return (
      <span>
        New to Floor?{' '}
        <a href={`${FLOOR_SITE}/#start`} className="font-medium text-primary hover:text-primary-hover">
          Ask for early access
        </a>
      </span>
    )
  }
  return (
    <>
      <span>
        Self-hosted at <span className="font-mono text-foreground">{window.location.host}</span>
      </span>
      <span>For Floor super admins and invited members only</span>
      {lockedOut ? (
        <span>
          Locked out? <span className="text-foreground">Ask a super admin to reset your password</span>
        </span>
      ) : null}
    </>
  )
}

/**
 * Sign-in and the invite / reset page: the form in a white card on the ground, and beside it (on
 * a wide screen) a dark panel about the whole product, with the floor illustration. `logo` puts
 * Floor's logo at the top of the card, for Floor's own pages (a product's sign-in page leaves it
 * off); `features` lists what Floor holds under the panel's words.
 */
export function AuthLayout({
  children,
  logo = false,
  badge,
  headline = 'The floor your connected products stand on.',
  body = 'Devices, data, auth, realtime and backends on one platform. Every product gets its own room, in its own colour.',
  footer,
  features = true,
}: {
  children: React.ReactNode
  logo?: boolean
  badge?: React.ReactNode
  headline?: string
  body?: string
  footer?: React.ReactNode
  features?: boolean
}) {
  return (
    <div className="flex min-h-screen flex-wrap gap-4 p-4">
      <section className="flex min-w-0 flex-[3_1_520px] flex-col items-center justify-center gap-[18px] px-1 py-10">
        <div className="flex w-full max-w-[400px] flex-col gap-5 rounded-xl border border-border bg-card p-7">
          {logo ? <FloorLogo height={28} /> : null}
          {children}
        </div>
        <div className="flex w-full max-w-[400px] flex-col gap-1 text-center text-[13px] text-muted-foreground">
          {footer ?? <ServerFooter />}
        </div>
      </section>
      <aside
        aria-label="About Floor"
        className="relative hidden min-h-[600px] min-w-0 flex-[2_1_420px] flex-col overflow-hidden rounded-2xl border border-border bg-attention text-[#F2F4F7] lg:flex"
      >
        <FloorArt className="absolute inset-0 block size-full" />
        <div
          aria-hidden="true"
          className="absolute inset-x-0 bottom-0 h-[46%] bg-[linear-gradient(color-mix(in_oklab,var(--attention)_0%,transparent),color-mix(in_oklab,var(--attention)_92%,transparent)_45%,var(--attention)_75%)]"
        />
        {badge ? (
          <span className="relative m-8 mb-0 inline-flex items-center gap-2 self-start rounded-full border border-white/10 bg-white/5 px-3 py-1 text-[13px] font-medium text-[#C9CFD8]">
            {badge}
          </span>
        ) : null}
        <div className="relative flex flex-1 flex-col justify-end gap-[18px] p-8">
          <h2 className="m-0 max-w-[440px] text-[26px] leading-[1.2] font-medium tracking-[-0.02em] text-balance text-[#F2F4F7]">
            {headline}
          </h2>
          <p className="m-0 max-w-[440px] text-[15px] leading-normal text-pretty text-[#9AA3AF]">{body}</p>
          {features ? (
            <ul aria-label="What's on Floor" className="m-0 mt-1 flex list-none flex-wrap gap-2 p-0">
              {FEATURES.map(({ label, icon: Icon }) => (
                <li
                  key={label}
                  className="inline-flex h-7 items-center gap-1.5 rounded-full border border-white/8 bg-white/5 px-[11px] text-[13px] font-medium text-[#C9CFD8]"
                >
                  <Icon className="size-3.5" strokeWidth={1.75} aria-hidden="true" />
                  {label}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      </aside>
    </div>
  )
}

export function PasswordInput({
  id,
  value,
  onChange,
  autoComplete,
  invalid,
}: {
  id: string
  value: string
  onChange: (v: string) => void
  autoComplete: string
  invalid?: boolean
}) {
  const [show, setShow] = useState(false)
  return (
    <div className="flex overflow-hidden rounded-md border border-input focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring">
      <input
        id={id}
        type={show ? 'text' : 'password'}
        autoComplete={autoComplete}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="min-h-11 min-w-0 flex-1 border-0 px-3 py-2.5 text-[15px] text-heading outline-none"
        aria-invalid={invalid}
      />
      <button
        type="button"
        onClick={() => setShow((s) => !s)}
        className="min-w-16 cursor-pointer border-0 border-l border-border bg-muted font-medium text-foreground"
      >
        {show ? 'Hide' : 'Show'}
      </button>
    </div>
  )
}
