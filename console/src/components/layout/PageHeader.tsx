import type * as React from 'react'

import { useDocumentTitle } from '@/lib/media'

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
  return (
    <div className="flex flex-wrap items-center justify-between gap-4">
      <div className="flex max-w-[680px] items-center gap-3.5">
        {leading}
        <div>
          <h1 className="m-0 text-[24px] font-semibold tracking-[-0.022em] text-heading">{title}</h1>
          {description ? <div className="mt-1.5 text-[14px] text-muted-foreground">{description}</div> : null}
        </div>
      </div>
      {actions ? <div className="flex flex-wrap gap-2">{actions}</div> : null}
    </div>
  )
}
