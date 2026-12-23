import { use } from 'react'
import type * as React from 'react'

import { BarTitle } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { cn } from '@/lib/utils'

export function PageHeader({
  title,
  description,
  actions,
  leading,
}: {
  title: React.ReactNode
  description?: React.ReactNode
  actions?: React.ReactNode
  leading?: React.ReactNode
}) {
  // Each page names its tab: "Devices · Floor".
  useDocumentTitle(typeof title === 'string' ? title : undefined)
  const repeated = use(BarTitle) === title
  return (
    // Beside the title while there's room, below it on a phone: never wrapped under it, half way.
    <div className="flex flex-col gap-4 @min-[600px]/pane:flex-row @min-[600px]/pane:items-center @min-[600px]/pane:justify-between @min-[600px]/pane:gap-6">
      <div className="flex max-w-[680px] min-w-0 items-center gap-3.5">
        {leading ? <span className="flex shrink-0 @max-[600px]/pane:hidden">{leading}</span> : null}
        <div className="min-w-0">
          <h1 className={cn('m-0 text-[24px] font-semibold tracking-[-0.022em] break-words text-heading', repeated && 'sr-only')}>{title}</h1>
          {description ? <div className={cn('text-[14px] text-pretty text-muted-foreground', !repeated && 'mt-1.5')}>{description}</div> : null}
        </div>
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap gap-2">{actions}</div> : null}
    </div>
  )
}
