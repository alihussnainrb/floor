import {
  PopoverContent as PopoverContentPrimitive,
  Popover as PopoverPrimitive,
  PopoverTrigger as PopoverTriggerPrimitive,
} from '@ui-sdk/react/popover'
import * as React from 'react'

import { cn } from '@/lib/utils'

type AnchorContext = { anchor: HTMLElement | null; setAnchor: (el: HTMLElement | null) => void }

const PopoverAnchorContext = React.createContext<AnchorContext | null>(null)

/** shadcn/ui Popover in Floor's theme, on the UI SDK's. */
function Popover(props: React.ComponentProps<typeof PopoverPrimitive>) {
  const [anchor, setAnchor] = React.useState<HTMLElement | null>(null)
  const value = React.useMemo(() => ({ anchor, setAnchor }), [anchor])
  return (
    <PopoverAnchorContext.Provider value={value}>
      <PopoverPrimitive {...props} />
    </PopoverAnchorContext.Provider>
  )
}

function PopoverTrigger(props: React.ComponentProps<typeof PopoverTriggerPrimitive>) {
  return <PopoverTriggerPrimitive {...props} />
}

function PopoverContent({
  className,
  align = 'center',
  sideOffset = 4,
  anchor,
  ...props
}: Omit<React.ComponentProps<typeof PopoverContentPrimitive>, 'className'> & { className?: string }) {
  const around = React.useContext(PopoverAnchorContext)
  return (
    <PopoverContentPrimitive
      align={align}
      sideOffset={sideOffset}
      anchor={anchor ?? around?.anchor}
      className={cn(
        'w-72 origin-(--transform-origin) rounded-[18px] border border-border bg-popover p-4 text-popover-foreground shadow-xl outline-hidden data-ending-style:animate-out data-ending-style:fill-mode-forwards data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95',
        className,
      )}
      {...props}
    />
  )
}

/**
 * An element the popover sits against instead of its trigger (the UI SDK's `anchor` on the
 * content, set from here). It renders a `div`; put the popover's `Popover` around it.
 */
function PopoverAnchor(props: React.ComponentProps<'div'>) {
  const around = React.useContext(PopoverAnchorContext)
  return <div data-slot="popover-anchor" {...props} ref={around?.setAnchor} />
}

export { Popover, PopoverAnchor, PopoverContent, PopoverTrigger }
