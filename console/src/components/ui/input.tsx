import { Input as InputPrimitive } from '@ui-sdk/react/input'
import { Label as LabelPrimitive } from '@ui-sdk/react/label'
import { Textarea as TextareaPrimitive } from '@ui-sdk/react/textarea'
import type * as React from 'react'

import { cn } from '@/lib/utils'

const fieldBase =
  'w-full min-w-0 rounded-md border border-input bg-white px-3 py-[9px] text-heading placeholder:text-muted-foreground disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-destructive'

function Input({ className, ...props }: Omit<React.ComponentProps<typeof InputPrimitive>, 'className'> & { className?: string }) {
  return <InputPrimitive className={cn(fieldBase, className)} {...props} />
}

function Textarea({ className, ...props }: Omit<React.ComponentProps<typeof TextareaPrimitive>, 'className'> & { className?: string }) {
  return <TextareaPrimitive className={cn(fieldBase, 'min-h-24 resize-y font-mono text-[13px]', className)} {...props} />
}

function Label({ className, ...props }: Omit<React.ComponentProps<typeof LabelPrimitive>, 'className'> & { className?: string }) {
  return <LabelPrimitive className={cn('font-medium text-heading', className)} {...props} />
}

/** Label, control and an optional hint or error underneath. */
function Field({
  label,
  htmlFor,
  hint,
  error,
  children,
  className,
}: {
  label: string
  htmlFor: string
  hint?: React.ReactNode
  error?: string | null
  children: React.ReactNode
  className?: string
}) {
  return (
    <div className={cn('flex flex-col gap-1.5', className)}>
      <Label htmlFor={htmlFor}>{label}</Label>
      {children}
      {error ? (
        <p className="m-0 text-[14px] text-destructive" role="alert">
          {error}
        </p>
      ) : hint ? (
        <p className="m-0 text-[14px] text-muted-foreground">{hint}</p>
      ) : null}
    </div>
  )
}

export { Field, Input, Label, Textarea }
