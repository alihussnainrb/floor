import { type ClassValue, clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

const PKT = 'Asia/Karachi'

/** `12 Sep 2026` in Pakistan time. */
export function formatDate(iso: string) {
  return new Intl.DateTimeFormat('en-GB', {
    day: 'numeric',
    month: 'short',
    year: 'numeric',
    timeZone: PKT,
  }).format(new Date(iso))
}

/** `12 Sep, 14:20` in Pakistan time. */
export function formatDateTime(iso: string) {
  return new Intl.DateTimeFormat('en-GB', {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: PKT,
  }).format(new Date(iso))
}

/** `Tuesday 3 November, 14:27 PKT` */
export function formatNowPkt(now = new Date()) {
  const day = new Intl.DateTimeFormat('en-GB', {
    weekday: 'long',
    day: 'numeric',
    month: 'long',
    timeZone: PKT,
  }).format(now)
  const time = new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: PKT,
  }).format(now)
  return `${day.replace(',', '')}, ${time} PKT`
}

/** `AK` for "Ayesha Khan". */
export function initials(name: string) {
  const parts = name.trim().split(/\s+/)
  const first = parts[0]?.[0] ?? ''
  const last = parts.length > 1 ? (parts[parts.length - 1]?.[0] ?? '') : ''
  return (first + last).toUpperCase()
}

function pktDay(d: Date) {
  return new Intl.DateTimeFormat('en-CA', { timeZone: PKT }).format(d)
}

/** `Today 14:20`, `Yesterday 09:10`, or `2 Nov` (Pakistan time). */
export function formatWhen(iso: string, now = new Date()) {
  const d = new Date(iso)
  const time = new Intl.DateTimeFormat('en-GB', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
    timeZone: PKT,
  }).format(d)
  if (pktDay(d) === pktDay(now)) return `Today ${time}`
  const yesterday = new Date(now.getTime() - 86_400_000)
  if (pktDay(d) === pktDay(yesterday)) return `Yesterday ${time}`
  return new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: PKT }).format(d)
}

/** Whole days from now until `iso` (0 if already past). */
export function daysUntil(iso: string, now = new Date()) {
  return Math.max(0, Math.ceil((new Date(iso).getTime() - now.getTime()) / 86_400_000))
}

/** `3.1 GB`, `18.7 MB`, `640 kB`, `12 B` (decimal units, as Postgres and S3 report). */
export function formatBytes(bytes: number) {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} kB`
  return `${bytes} B`
}
