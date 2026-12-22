import { Tabs as TabsPrimitive, TabsList as TabsListPrimitive, TabsPanel, TabsTab } from '@ui-sdk/react/tabs'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/** shadcn/ui Tabs in Floor's theme, on the UI SDK's: a pill-shaped list with the current tab raised. */
function Tabs({
  className,
  ...props
}: Omit<React.ComponentProps<typeof TabsPrimitive>, 'className'> & { className?: string }) {
  return <TabsPrimitive className={cn('flex flex-col gap-2', className)} {...props} />
}

function TabsList({
  className,
  ...props
}: Omit<React.ComponentProps<typeof TabsListPrimitive>, 'className'> & { className?: string }) {
  return (
    <TabsListPrimitive
      className={cn(
        // Too many for the width slide sideways; the padding leaves room for a focus ring.
        '-m-1 inline-flex w-fit max-w-[calc(100%+0.5rem)] items-center justify-start gap-1 overflow-x-auto p-1 text-muted-foreground [scrollbar-width:none]',
        className,
      )}
      {...props}
    />
  )
}

function TabsTrigger({
  className,
  ...props
}: Omit<React.ComponentProps<typeof TabsTab>, 'className'> & { className?: string }) {
  return (
    <TabsTab
      className={cn(
        "inline-flex flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-full border border-border px-3 py-1 text-[13px] whitespace-nowrap transition-[color,box-shadow] hover:text-heading focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-1 data-disabled:pointer-events-none data-disabled:opacity-50 data-[selected]:border-[color-mix(in_oklab,var(--border)_60%,var(--ink)_12%)] data-[selected]:bg-active data-[selected]:font-medium data-[selected]:text-heading [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
        className,
      )}
      {...props}
    />
  )
}

function TabsContent({
  className,
  ...props
}: Omit<React.ComponentProps<typeof TabsPanel>, 'className'> & { className?: string }) {
  return <TabsPanel className={cn('flex-1 outline-none', className)} {...props} />
}

export { Tabs, TabsContent, TabsList, TabsTrigger }
