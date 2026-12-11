import { ToggleGroup as ToggleGroupPrimitive, Toggle as TogglePrimitive } from '@ui-sdk/react/toggle'
import type { VariantProps } from 'class-variance-authority'
import * as React from 'react'

import { toggleVariants } from '@/components/ui/toggle'
import { cn } from '@/lib/utils'

const ToggleGroupContext = React.createContext<VariantProps<typeof toggleVariants>>({
  size: 'default',
  variant: 'default',
})

/**
 * Radix's value shape, over the UI SDK's list: `type="single"` takes and gives a string (`''`
 * when nothing is pressed), `type="multiple"` an array.
 */
type ToggleGroupValue =
  | { type: 'single'; value?: string; defaultValue?: string; onValueChange?: (value: string) => void }
  | { type: 'multiple'; value?: string[]; defaultValue?: string[]; onValueChange?: (value: string[]) => void }

const toList = (v: string | string[]) => (Array.isArray(v) ? v : v ? [v] : [])

/** shadcn/ui ToggleGroup. With `variant="segment"` it's a pill-shaped row with the pick raised. */
function ToggleGroup({
  className,
  variant,
  size,
  children,
  type,
  value,
  defaultValue,
  onValueChange,
  ...props
}: Omit<
  React.ComponentProps<typeof ToggleGroupPrimitive>,
  'className' | 'children' | 'value' | 'defaultValue' | 'onValueChange' | 'multiple'
> & { className?: string; children?: React.ReactNode } & VariantProps<typeof toggleVariants> &
  ToggleGroupValue) {
  const multiple = type === 'multiple'
  return (
    <ToggleGroupPrimitive
      data-variant={variant}
      data-size={size}
      multiple={multiple}
      {...(value !== undefined && { value: toList(value) })}
      {...(defaultValue !== undefined && { defaultValue: toList(defaultValue) })}
      onValueChange={(next) => {
        if (multiple) (onValueChange as ((v: string[]) => void) | undefined)?.(next)
        else (onValueChange as ((v: string) => void) | undefined)?.(next[0] ?? '')
      }}
      className={cn(
        'group/toggle-group flex w-fit items-center gap-0.5 rounded-full data-[variant=segment]:border data-[variant=segment]:border-border data-[variant=segment]:bg-field data-[variant=segment]:p-0.5',
        className,
      )}
      {...props}
    >
      <ToggleGroupContext.Provider value={{ variant, size }}>
        {children}
      </ToggleGroupContext.Provider>
    </ToggleGroupPrimitive>
  )
}

function ToggleGroupItem({
  className,
  children,
  variant,
  size,
  ...props
}: Omit<React.ComponentProps<typeof TogglePrimitive>, 'className'> & {
  className?: string
} & VariantProps<typeof toggleVariants>) {
  const context = React.useContext(ToggleGroupContext)
  return (
    <TogglePrimitive
      data-variant={context.variant || variant}
      data-size={context.size || size}
      className={cn(
        toggleVariants({ variant: context.variant || variant, size: context.size || size }),
        // A segment is as wide as its label (equal widths cut "Like the console" off); a
        // stretched group shares its extra room among them.
        'min-w-0 flex-1 shrink-0 focus:z-10 focus-visible:z-10 data-[variant=segment]:min-w-fit data-[variant=segment]:flex-auto',
        className,
      )}
      {...props}
    >
      {children}
    </TogglePrimitive>
  )
}

export { ToggleGroup, ToggleGroupItem }
