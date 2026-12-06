import { cva, type VariantProps } from 'class-variance-authority'
import { Toggle as TogglePrimitive } from 'radix-ui'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/**
 * shadcn/ui Toggle in Floor's theme. `segment` is one choice in a pill-shaped ToggleGroup, the
 * picked one raised in white.
 */
const toggleVariants = cva(
  "inline-flex cursor-pointer items-center justify-center gap-2 rounded-full text-[13.5px] whitespace-nowrap transition-[color,box-shadow] outline-none hover:text-heading focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
  {
    variants: {
      variant: {
        default:
          'bg-transparent text-muted-foreground hover:bg-muted data-[state=on]:bg-accent data-[state=on]:text-accent-foreground',
        outline:
          'border border-input bg-transparent text-muted-foreground hover:bg-muted data-[state=on]:border-heading data-[state=on]:text-heading',
        segment:
          'text-muted-foreground data-[state=on]:bg-white data-[state=on]:font-medium data-[state=on]:text-heading data-[state=on]:shadow-sm',
      },
      size: { default: 'h-8 min-w-8 px-3', sm: 'h-7 min-w-7 px-2.5', lg: 'h-10 min-w-10 px-3.5' },
    },
    defaultVariants: { variant: 'default', size: 'default' },
  },
)

function Toggle({
  className,
  variant,
  size,
  ...props
}: React.ComponentProps<typeof TogglePrimitive.Root> & VariantProps<typeof toggleVariants>) {
  return (
    <TogglePrimitive.Root
      data-slot="toggle"
      className={cn(toggleVariants({ variant, size, className }))}
      {...props}
    />
  )
}

export { Toggle, toggleVariants }
