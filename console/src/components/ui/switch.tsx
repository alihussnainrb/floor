import { Switch as SwitchPrimitive, SwitchThumb } from '@ui-sdk/react/switch'
import type * as React from 'react'

import { cn } from '@/lib/utils'

function Switch({
  className,
  ...props
}: Omit<React.ComponentProps<typeof SwitchPrimitive>, 'className'> & { className?: string }) {
  return (
    <SwitchPrimitive
      className={cn(
        'inline-flex h-[22px] w-[38px] shrink-0 cursor-pointer items-center rounded-full border border-transparent bg-[color-mix(in_oklab,var(--ink)_16%,transparent)] transition-colors data-checked:bg-primary data-disabled:cursor-not-allowed data-disabled:opacity-50',
        className,
      )}
      {...props}
    >
      <SwitchThumb className="block size-[18px] translate-x-px rounded-full bg-white shadow transition-transform data-checked:translate-x-[17px]" />
    </SwitchPrimitive>
  )
}

export { Switch }
