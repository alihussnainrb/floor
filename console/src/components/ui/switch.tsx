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
        'inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border border-transparent bg-input transition-colors data-checked:bg-primary data-disabled:cursor-not-allowed data-disabled:opacity-50',
        className,
      )}
      {...props}
    >
      <SwitchThumb className="block size-5 translate-x-0.5 rounded-full bg-white shadow transition-transform data-checked:translate-x-[21px]" />
    </SwitchPrimitive>
  )
}

export { Switch }
