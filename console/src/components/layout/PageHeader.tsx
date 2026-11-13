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
    <div className="flex flex-wrap items-end justify-between gap-4">
      <div className="flex max-w-[680px] items-center gap-3.5">
        {leading}
        <div>
          <h1 className="m-0 text-[28px] font-extrabold tracking-[-0.01em] text-heading">{title}</h1>
          {description ? <div className="mt-1 text-subtle">{description}</div> : null}
        </div>
      </div>
      {actions ? <div className="flex flex-wrap gap-2.5">{actions}</div> : null}
    </div>
  )
}
