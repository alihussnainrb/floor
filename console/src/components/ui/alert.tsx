import { cva, type VariantProps } from 'class-variance-authority'
import { CircleAlertIcon, InfoIcon, TriangleAlertIcon } from 'lucide-react'
import type * as React from 'react'

import { cn } from '@/lib/utils'

const alertVariants = cva('flex flex-wrap items-start gap-3 rounded-xl border px-4 py-3.5', {
  variants: {
    tone: {
      warning: 'border-warning-border bg-warning-bg text-warning-ink',
      danger: 'border-destructive-border bg-destructive-bg text-destructive',
      info: 'border-accent-border bg-accent text-accent-foreground',
    },
  },
  defaultVariants: { tone: 'warning' },
})

const icons = {
  warning: TriangleAlertIcon,
  danger: CircleAlertIcon,
  info: InfoIcon,
}

function Alert({
  className,
  tone,
  children,
  ...props
}: React.ComponentProps<'div'> & VariantProps<typeof alertVariants>) {
  const Icon = icons[tone ?? 'warning']
  return (
    // Errors are announced at once; warnings and notes politely.
    <div
      role={tone === 'danger' ? 'alert' : 'status'}
      className={cn(alertVariants({ tone }), className)}
      {...props}
    >
      <Icon className="mt-0.5 size-5 shrink-0" aria-hidden="true" />
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  )
}

export { Alert }
