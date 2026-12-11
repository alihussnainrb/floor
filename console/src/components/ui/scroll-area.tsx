import {
  ScrollAreaContent,
  ScrollAreaCorner,
  ScrollArea as ScrollAreaPrimitive,
  ScrollAreaScrollToEnd,
  ScrollAreaScrollbar,
  ScrollAreaThumb,
  ScrollAreaViewport,
} from '@ui-sdk/react/scroll-area'
import { ArrowDownIcon } from 'lucide-react'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/** shadcn/ui ScrollArea on the UI SDK's: a designed scrollbar in place of the browser's. */
function ScrollArea({
  className,
  children,
  toEnd,
  ...props
}: Omit<React.ComponentProps<typeof ScrollAreaPrimitive>, 'className'> & {
  className?: string
  /** A button that returns to the end when you've scrolled away (a conversation). */
  toEnd?: boolean
}) {
  return (
    <ScrollAreaPrimitive className={cn('relative', className)} {...props}>
      <ScrollAreaViewport className="size-full rounded-[inherit] transition-[color,box-shadow] outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-1">
        <ScrollAreaContent>{children}</ScrollAreaContent>
      </ScrollAreaViewport>
      <ScrollBar />
      {toEnd ? (
        <ScrollAreaScrollToEnd
          aria-label="Scroll to the latest"
          className="absolute bottom-2 left-1/2 flex size-8 -translate-x-1/2 cursor-pointer items-center justify-center rounded-full border border-border bg-popover text-subtle opacity-0 shadow-float transition-opacity hover:text-ink data-visible:opacity-100"
        >
          <ArrowDownIcon className="size-4" aria-hidden="true" />
        </ScrollAreaScrollToEnd>
      ) : null}
      <ScrollAreaCorner />
    </ScrollAreaPrimitive>
  )
}

function ScrollBar({
  className,
  orientation = 'vertical',
  ...props
}: Omit<React.ComponentProps<typeof ScrollAreaScrollbar>, 'className'> & { className?: string }) {
  return (
    <ScrollAreaScrollbar
      orientation={orientation}
      className={cn(
        'flex touch-none p-px opacity-0 transition-[opacity,colors] select-none data-visible:opacity-100',
        orientation === 'vertical' && 'h-full w-2.5 border-l border-l-transparent',
        orientation === 'horizontal' && 'h-2.5 flex-col border-t border-t-transparent',
        className,
      )}
      {...props}
    >
      <ScrollAreaThumb className="relative flex-1 rounded-full bg-[color-mix(in_oklab,var(--ink)_14%,transparent)]" />
    </ScrollAreaScrollbar>
  )
}

export { ScrollArea, ScrollBar }
