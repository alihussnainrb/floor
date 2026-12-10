import { CheckboxIndicator, Checkbox as CheckboxPrimitive } from '@ui-sdk/react/checkbox'
import { CheckIcon } from 'lucide-react'
import type * as React from 'react'

import { cn } from '@/lib/utils'

/** Designed checkbox (UI SDK) in Floor's theme. Pair with a `<label htmlFor>`. */
function Checkbox({
  className,
  ...props
}: Omit<React.ComponentProps<typeof CheckboxPrimitive>, 'className'> & { className?: string }) {
  return (
    <CheckboxPrimitive
      className={cn(
        'inline-flex size-[18px] shrink-0 cursor-pointer items-center justify-center rounded-[5px] border border-input bg-field text-primary-foreground transition-colors hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring data-disabled:cursor-not-allowed data-disabled:opacity-50 data-checked:border-primary data-checked:bg-primary',
        className,
      )}
      {...props}
    >
      <CheckboxIndicator>
        <CheckIcon className="size-3.5" strokeWidth={3} aria-hidden="true" />
      </CheckboxIndicator>
    </CheckboxPrimitive>
  )
}

export { Checkbox }
