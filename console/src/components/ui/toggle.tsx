import { Toggle as TogglePrimitive } from '@ui-sdk/react/toggle'
import { cva, type VariantProps } from 'class-variance-authority'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/**
 * shadcn/ui Toggle in Floor's theme, on the UI SDK's. `segment` is one choice in a pill-shaped
 * ToggleGroup, the picked one raised in white.
 */
const toggleVariants = cva(
  "inline-flex cursor-pointer items-center justify-center gap-2 rounded-full text-[13px] whitespace-nowrap transition-[color,box-shadow] outline-none hover:text-heading focus-visible:ring-[3px] focus-visible:ring-ring/50 data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default:
          'bg-transparent text-muted-foreground hover:bg-muted data-pressed:bg-active data-pressed:text-heading',
        outline:
          'border border-input bg-transparent text-muted-foreground hover:bg-muted data-pressed:border-heading data-pressed:text-heading',
        segment:
          'text-muted-foreground data-pressed:bg-active data-pressed:font-medium data-pressed:text-heading data-pressed:shadow-[inset_0_0_0_1px_var(--border)]',
      },
      size: { default: 'h-7 min-w-7 px-3', sm: 'h-6 min-w-6 px-2.5', lg: 'h-9 min-w-9 px-3.5' },
    },
    defaultVariants: { variant: 'default', size: 'default' },
  },
)

function Toggle({
  className,
  variant,
  size,
  ...props
}: Omit<React.ComponentProps<typeof TogglePrimitive>, 'className'> & {
  className?: string
} & VariantProps<typeof toggleVariants>) {
  return (
    <TogglePrimitive
      className={cn(toggleVariants({ variant, size, className }))}
      {...props}
    />
  )
}

export { Toggle, toggleVariants }
