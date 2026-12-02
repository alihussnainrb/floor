import { CheckIcon, ChevronDownIcon } from 'lucide-react'
import { Select as SelectPrimitive } from 'radix-ui'
import type * as React from 'react'

import { cn } from '@/lib/utils'

// Radix doesn't allow an empty item value; "" (None / All / No access) maps to this.
const EMPTY = '__empty__'

export interface SelectOption {
  value: string
  label: React.ReactNode
  disabled?: boolean
}

/** Designed dropdown (Radix Select) in the InLights theme. `""` is a valid option value. */
function Select({
  value,
  onValueChange,
  options,
  id,
  placeholder,
  disabled,
  className,
  'aria-label': ariaLabel,
}: {
  value: string
  onValueChange: (value: string) => void
  options: SelectOption[]
  id?: string
  placeholder?: string
  disabled?: boolean
  className?: string
  'aria-label'?: string
}) {
  // "" is a real choice only when an option has it; otherwise it means nothing chosen yet, and
  // Radix shows the placeholder for "".
  const emptyIsOption = options.some((o) => o.value === '')
  return (
    <SelectPrimitive.Root
      value={value === '' && emptyIsOption ? EMPTY : value}
      onValueChange={(v) => onValueChange(v === EMPTY ? '' : v)}
      disabled={disabled}
    >
      <SelectPrimitive.Trigger
        id={id}
        aria-label={ariaLabel}
        data-slot="select-trigger"
        className={cn(
          'inline-flex min-h-10 cursor-pointer items-center justify-between gap-2 rounded-md border border-input bg-white px-3 py-2 text-left whitespace-nowrap text-heading data-[placeholder]:text-muted-foreground hover:border-[#A9B2AC] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-60 data-[state=open]:border-brand [&>span]:truncate',
          className,
        )}
      >
        <SelectPrimitive.Value placeholder={placeholder} />
        <SelectPrimitive.Icon asChild>
          <ChevronDownIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          position="popper"
          sideOffset={4}
          className="z-[60] max-h-[min(320px,var(--radix-select-content-available-height))] min-w-[var(--radix-select-trigger-width)] overflow-hidden rounded-lg border border-border bg-white p-1 shadow-[0_16px_40px_-16px_rgba(30,38,33,0.22)] data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=open]:zoom-in-95 data-[side=bottom]:slide-in-from-top-1"
        >
          <SelectPrimitive.Viewport>
            {options.map((o) => (
              <SelectPrimitive.Item
                key={o.value}
                value={o.value === '' ? EMPTY : o.value}
                disabled={o.disabled}
                className="relative flex cursor-pointer items-center rounded-sm py-2 pr-8 pl-2.5 text-heading outline-none select-none data-[disabled]:pointer-events-none data-[disabled]:opacity-50 data-[highlighted]:bg-accent data-[highlighted]:text-accent-foreground data-[state=checked]:font-medium"
              >
                <SelectPrimitive.ItemText>{o.label}</SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="absolute right-2.5 inline-flex">
                  <CheckIcon className="size-4 text-brand" aria-hidden="true" />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  )
}

export { Select }
