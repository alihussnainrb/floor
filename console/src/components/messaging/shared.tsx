import type * as React from 'react'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { Badge } from '@/components/ui/badge'
import type { MessageStatus } from '@/lib/api'
import { cn } from '@/lib/utils'

const tone = {
  queued: 'neutral',
  sending: 'neutral',
  sent: 'info',
  delivered: 'success',
  read: 'success',
  failed: 'danger',
  received: 'brand',
} as const

const label: Record<MessageStatus, string> = {
  queued: 'Queued',
  sending: 'Queued',
  sent: 'Sent',
  delivered: 'Delivered',
  read: 'Read ✓✓',
  failed: 'Failed',
  received: 'Received',
}

export function MessageBadge({ status }: { status: MessageStatus }) {
  return <Badge tone={tone[status]}>{label[status]}</Badge>
}

/** Urdu in Nastaliq, right to left; anything else as is. */
export function LangText({
  lang,
  className,
  children,
}: {
  lang?: string | null
  className?: string
  children: React.ReactNode
}) {
  if (lang !== 'ur') return <span className={className}>{children}</span>
  return (
    <span lang="ur" dir="rtl" className={cn('block text-right font-urdu leading-[2.1]', className)}>
      {children}
    </span>
  )
}


/** Each tab's own title and action, then the Messaging tabs. */
export function MessagingHeader({
  title,
  description,
  actions,
}: {
  title: string
  description: React.ReactNode
  actions?: React.ReactNode
}) {
  return (
    <>
      <PageHeader title={title} description={description} actions={actions} />
      <SectionTabs
        label="Messaging sections"
        tabs={[
          { to: '/messaging', end: true, label: 'Numbers' },
          { to: '/messaging/templates', label: 'Templates' },
          { to: '/messaging/log', label: 'Message log' },
          { to: '/messaging/email', label: 'Email senders' },
        ]}
      />
    </>
  )
}

/** "+92 3•• ••• 6612" for phone numbers, "nadia.hussain@…" for email: who, without all of it. */
export function maskRecipient(to: string) {
  const at = to.indexOf('@')
  if (at > 0) return `${to.slice(0, at)}@…`
  const digits = to.replace(/\D/g, '')
  if (digits.length < 8) return to
  return `+${digits.slice(0, 2)} ${digits.slice(2, 3)}•• ••• ${digits.slice(-4)}`
}
