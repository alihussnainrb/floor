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
