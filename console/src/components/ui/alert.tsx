import { cva, type VariantProps } from 'class-variance-authority'
import { CircleAlertIcon, InfoIcon, TriangleAlertIcon } from 'lucide-react'
import type * as React from 'react'

import { cn } from '@/lib/utils'

// A quiet card with a tinted chip: the chip says how bad it is, the words stay easy to read.
const chipVariants = cva('flex size-7 shrink-0 items-center justify-center rounded-lg', {
  variants: {
    tone: {
      warning: 'bg-warning-bg text-warning',
      danger: 'bg-destructive-bg text-destructive',
      info: 'bg-accent text-brand',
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
}: React.ComponentProps<'div'> & VariantProps<typeof chipVariants>) {
  const Icon = icons[tone ?? 'warning']
  return (
    // Errors are announced at once; warnings and notes politely.
    <div
      role={tone === 'danger' ? 'alert' : 'status'}
      className={cn('flex items-start gap-3 rounded-xl border border-border bg-inner px-3.5 py-3 text-foreground', className)}
      {...props}
    >
      <span aria-hidden="true" className={chipVariants({ tone })}>
        <Icon className="size-4" />
      </span>
      <div className="min-w-0 flex-1 py-[3px] [overflow-wrap:anywhere]">{children}</div>
    </div>
  )
}

export { Alert }
