import { useState } from 'react'
import type * as React from 'react'

import { FloorLogo, FloorMark } from '@/components/brand/FloorLogo'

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

/**
 * Navy brand panel + form panel, shared by sign-in and the invite / reset page. `logo` puts
 * Floor's logo above the form, for Floor's own pages (a product's sign-in page leaves it off).
 */
export function AuthLayout({
  children,
  logo = false,
  badge = (
    <>
      <FloorMark size={16} tone="dark" />
      Floor console
    </>
  ),
  headline = 'One platform under every InLights product.',
  body = 'Projects, devices, messaging, video and data for Smart Access Control, Smart Traffic, Street Lights and what comes next.',
  footer = 'Floor · the InLights platform',
}: {
  children: React.ReactNode
  logo?: boolean
  badge?: React.ReactNode
  headline?: string
  body?: string
  footer?: string
}) {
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
          <span className="inline-flex items-center gap-2 self-start rounded-full border border-white/16 bg-white/8 px-3 py-1 text-[13px] font-semibold">
            {badge}
          </span>
          <p className="m-0 text-[32px] leading-[1.2] font-extrabold text-white">{headline}</p>
          <p className="m-0 text-[#A7B0B7]">{body}</p>
        </div>
        <div className="relative text-[13px] text-[#A7B0B7]">{footer}</div>
      </section>
      <section className="flex flex-1 items-center justify-center px-6 py-12 sm:px-14">
        {logo ? (
          <div className="flex w-full max-w-[400px] flex-col gap-10">
            <FloorLogo height={28} />
            {children}
          </div>
        ) : (
          children
        )}
      </section>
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
    <div className="flex overflow-hidden rounded-sm border border-input focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring">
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
        className="min-w-16 cursor-pointer border-0 border-l border-border bg-background font-semibold text-foreground"
      >
        {show ? 'Hide' : 'Show'}
      </button>
    </div>
  )
}
