import type { LucideIcon } from 'lucide-react'
import type * as React from 'react'

import { Card } from '@/components/ui/card'

/** A page or list with nothing in it yet: what will be here, and the one thing to press first. */
export function EmptyState({
  icon: Icon,
  title,
  children,
  action,
}: {
  icon: LucideIcon
  title: React.ReactNode
  children: React.ReactNode
  /** One button, or a main one and a quieter one. */
  action?: React.ReactNode
}) {
  return (
    <Card className="items-start gap-3 p-6">
      <span className="grid size-10 place-items-center rounded-lg bg-muted text-muted-foreground" aria-hidden="true">
        <Icon className="size-5" />
      </span>
      <h2 className="m-0 text-[17px] font-medium text-heading">{title}</h2>
      <p className="m-0 max-w-[560px] text-muted-foreground">{children}</p>
      {action ? <div className="mt-1 flex flex-wrap items-center gap-2">{action}</div> : null}
    </Card>
  )
}
