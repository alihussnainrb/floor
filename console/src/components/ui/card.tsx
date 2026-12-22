import type * as React from 'react'

import { cn } from '@/lib/utils'

/**
 * A card is a pane: the card colour, a soft border and 12px corners. A card with a header gets a
 * hairline under it and its content below (index.css, "Cards"). A card that sets its own padding
 * lays out its header itself.
 */
function Card({ className, ...props }: React.ComponentProps<'section'>) {
  const shell = !/(^|\s)p[xy]?-/.test(className ?? '')
  return (
    <section
      data-slot="card"
      data-shell={shell ? '' : undefined}
      className={cn('flex flex-col rounded-xl border border-border bg-card', className)}
      {...props}
    />
  )
}

function CardHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      data-slot="card-header"
      className={cn('flex min-h-12 flex-wrap items-center justify-between gap-x-3 gap-y-0.5 px-4 py-2.5', className)}
      {...props}
    />
  )
}

function CardTitle({ className, ...props }: React.ComponentProps<'h2'>) {
  return <h2 data-slot="card-title" className={cn('m-0 text-[14px] font-medium text-heading', className)} {...props} />
}

function CardDescription({ className, ...props }: React.ComponentProps<'p'>) {
  return <p data-slot="card-description" className={cn('m-0 text-[13px] text-muted-foreground', className)} {...props} />
}

function CardContent({ className, ...props }: React.ComponentProps<'div'>) {
  return <div data-slot="card-content" className={cn('px-4 py-4', className)} {...props} />
}

export { Card, CardContent, CardDescription, CardHeader, CardTitle }
