import { cva, type VariantProps } from 'class-variance-authority'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/** Status pill. Each tone pairs a text colour with its own light tint, as in the design. */
const badgeVariants = cva(
  'inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border px-2 py-px text-[12px] font-medium',
  {
    variants: {
      tone: {
        success: 'border-success-border bg-success-bg text-success',
        warning: 'border-warning-border bg-warning-bg text-warning',
        danger: 'border-destructive-border bg-destructive-bg text-destructive',
        info: 'border-transparent bg-info-bg text-info',
        brand: 'border-accent-border bg-accent text-accent-foreground',
        neutral: 'border-border bg-transparent text-subtle',
      },
    },
    defaultVariants: { tone: 'neutral' },
  },
)

function Badge({
  className,
  tone,
  ...props
}: React.ComponentProps<'span'> & VariantProps<typeof badgeVariants>) {
  return <span data-slot="badge" className={cn(badgeVariants({ tone }), className)} {...props} />
}

export { Badge, badgeVariants }
