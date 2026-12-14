import { MailIcon, WebhookIcon } from 'lucide-react'
import {
  siApple,
  siBrevo,
  siExpo,
  siFirebase,
  siGmail,
  siIcloud,
  siMailchimp,
  siMailgun,
  siMailtrap,
  siResend,
  siSparkpost,
  siVonage,
  siWhatsapp,
  siZoho,
} from 'simple-icons'

import aws from '@/assets/providers/aws.svg'
import mailpit from '@/assets/providers/mailpit.svg'
import microsoft from '@/assets/providers/microsoft.svg'
import twilio from '@/assets/providers/twilio.svg'
import type { ProviderKind } from '@/lib/api'
import { cn } from '@/lib/utils'

// Brand marks from Simple Icons (CC0). Those it lacks are files in assets/providers: Twilio,
// AWS and Microsoft from svgl (MIT), Mailpit's own (MIT). Postmark has none: a monogram in its colour.
type Mark = { path: string; hex: string } | { src: string } | { text: string; bg: string; fg: string }

const MARKS: Partial<Record<ProviderKind, Mark>> = {
  resend: siResend,
  vonage: siVonage,
  expo: siExpo,
  fcm: siFirebase,
  apns: siApple,
  ses: { src: aws },
  postmark: { text: 'P', bg: '#FFDE00', fg: '#000000' },
  twilio: { src: twilio },
  whatsapp_cloud: siWhatsapp,
}

// An SMTP provider shows the mail service it goes through, known by its host, or else by the
// name it was given (a local Mailpit's host is only an address).
const SMTP: [host: RegExp, name: RegExp, Mark][] = [
  [/(^|\.)(gmail|googlemail)\.com$/, /\b(gmail|google workspace)\b/, siGmail],
  [/(^|\.)mailgun\.org$/, /\bmailgun\b/, siMailgun],
  [/(^|\.)(brevo|sendinblue)\.com$/, /\b(brevo|sendinblue)\b/, siBrevo],
  [/(^|\.)sparkpostmail\.com$/, /\bsparkpost\b/, siSparkpost],
  [/(^|\.)mailtrap\.io$/, /\bmailtrap\b/, siMailtrap],
  [/(^|\.)zoho(mail)?\.[a-z.]+$/, /\bzoho\b/, siZoho],
  [/(^|\.)mail\.me\.com$/, /\bicloud\b/, siIcloud],
  [/(^|\.)mandrillapp\.com$/, /\b(mandrill|mailchimp)\b/, siMailchimp],
  [/(^|\.)resend\.com$/, /\bresend\b/, siResend],
  [/^email-smtp\.[a-z0-9-]+\.amazonaws\.com$/, /\b(ses|amazon)\b/, MARKS.ses!],
  [/(^|\.)postmarkapp\.com$/, /\bpostmark\b/, MARKS.postmark!],
  [/(^|\.)(office365|outlook)\.com$/, /\b(outlook|office 365|microsoft)\b/, { src: microsoft }],
  [/mailpit/, /\bmailpit\b/, { src: mailpit }],
]

function smtpMark(host?: string, name?: string) {
  const h = host?.trim().toLowerCase()
  const n = name?.trim().toLowerCase()
  return (h && SMTP.find(([re]) => re.test(h))?.[2]) || (n && SMTP.find(([, re]) => re.test(n))?.[2]) || undefined
}

const sizes = {
  sm: { box: 'size-7 rounded-[8px]', icon: 'size-4', text: 'text-[9px]' },
  md: { box: 'size-10 rounded-[10px]', icon: 'size-[22px]', text: 'text-[12px]' },
  lg: { box: 'size-12 rounded-[12px]', icon: 'size-[26px]', text: 'text-[14px]' },
}

/** The service's logo on a small tile. For SMTP, give the host and name to show the mail service's own. */
export function ProviderLogo({
  kind,
  host,
  name,
  size = 'md',
  className,
}: {
  kind: ProviderKind
  host?: string
  name?: string
  size?: keyof typeof sizes
  className?: string
}) {
  const s = sizes[size]
  const mark = kind === 'smtp' ? smtpMark(host, name) : MARKS[kind]
  return (
    <span
      aria-hidden="true"
      className={cn('inline-flex shrink-0 items-center justify-center border border-border bg-card', s.box, className)}
    >
      {mark && 'text' in mark ? (
        <span
          className={cn('inline-flex items-center justify-center rounded-[5px] font-bold', s.icon, s.text)}
          style={{ background: mark.bg, color: mark.fg }}
        >
          {mark.text}
        </span>
      ) : mark && 'src' in mark ? (
        <img src={mark.src} alt="" className={cn(s.icon, 'object-contain')} />
      ) : mark ? (
        <svg viewBox="0 0 24 24" className={s.icon} fill={`#${mark.hex}`}>
          <path d={mark.path} />
        </svg>
      ) : kind === 'webhook' ? (
        <WebhookIcon className={cn(s.icon, 'text-foreground')} />
      ) : (
        <MailIcon className={cn(s.icon, 'text-foreground')} />
      )}
    </span>
  )
}
