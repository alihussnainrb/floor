import type * as React from 'react'

import { cn } from '@/lib/utils'

/**
 * A card is white with a hairline. A card with a header becomes a tinted shell: the header sits
 * on the tint and everything after it on a white inset (index.css, "Cards"). A card that sets its
 * own padding lays out its header itself, so it stays white.
 */
function Card({ className, ...props }: React.ComponentProps<'section'>) {
  const shell = !/(^|\s)p[xy]?-/.test(className ?? '')
  return (
    <section
      data-slot="card"
      data-shell={shell ? '' : undefined}
      className={cn(
        'flex flex-col rounded-2xl border border-border bg-card',
        'data-[shell]:has-[>[data-slot=card-header]]:border-transparent data-[shell]:has-[>[data-slot=card-header]]:bg-shell data-[shell]:has-[>[data-slot=card-header]]:p-[5px]',
        className,
      )}
      {...props}
    />
  )
}

function CardHeader({ className, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      data-slot="card-header"
      className={cn('flex items-center justify-between gap-3 px-[13px] pt-[9px] pb-[11px]', className)}
      {...props}
    />
  )
}

function CardTitle({ className, ...props }: React.ComponentProps<'h2'>) {
  return (
    <h2
      data-slot="card-title"
      className={cn('m-0 text-[15px] font-medium text-heading', className)}
      {...props}
    />
  )
}

function CardDescription({ className, ...props }: React.ComponentProps<'p'>) {
  return (
    <p
      data-slot="card-description"
      className={cn('m-0 text-[14px] text-muted-foreground', className)}
      {...props}
    />
  )
}

function CardContent({ className, ...props }: React.ComponentProps<'div'>) {
  return <div data-slot="card-content" className={cn('px-[18px] py-4', className)} {...props} />
}

export { Card, CardContent, CardDescription, CardHeader, CardTitle }
