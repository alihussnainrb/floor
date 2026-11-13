import type * as React from 'react'

import { Dialog, DialogTitle, SheetContent } from '@/components/ui/dialog'
import { useMediaQuery } from '@/lib/media'

/**
 * A list with a detail panel for the picked row. Side by side on wide screens; below
 * `wideAt` the detail opens as a bottom sheet over the list, so picking a row on a phone
 * shows it at once instead of somewhere below the whole list.
 */
export function MasterDetail({
  list,
  detail,
  open,
  sheetOpen,
  onClose,
  title,
  wideAt = 900,
}: {
  list: React.ReactNode
  detail: React.ReactNode
  /** Whether the panel shows beside the list (wide screens). */
  open: boolean
  /**
   * Whether the sheet is up on a phone: only once a row was picked, where the wide panel may
   * show a default row (the first failure).
   */
  sheetOpen?: boolean
  onClose: () => void
  /** The panel's name, for screen readers when it's a sheet. */
  title: string
  wideAt?: number
}) {
  const wide = useMediaQuery(`(min-width: ${wideAt}px)`)
  if (wide) {
    return (
      <div className="flex flex-wrap items-start gap-4">
        {list}
        {open ? detail : null}
      </div>
    )
  }
  return (
    <>
      {list}
      <Dialog open={sheetOpen ?? open} onOpenChange={(o) => (o ? null : onClose())}>
        <SheetContent side="bottom" aria-describedby={undefined}>
          <DialogTitle className="sr-only">{title}</DialogTitle>
          {detail}
        </SheetContent>
      </Dialog>
    </>
  )
}
