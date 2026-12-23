import {
  Select as SelectPrimitive,
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectTrigger,
  SelectValue,
} from '@ui-sdk/react/select'
import { CheckIcon, ChevronDownIcon } from 'lucide-react'
import { isValidElement, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

// "" (None / All / No access) is a real choice here; the list knows it by this value, so it
// can't be mistaken for nothing chosen yet.
const EMPTY = '__empty__'

export interface SelectOption {
  value: string
  label: ReactNode
  disabled?: boolean
}

/** The words in a label, for typeahead and for the assistant, which reads the list as text. */
function textOf(node: ReactNode): string {
  if (node == null || typeof node === 'boolean') return ''
  if (typeof node === 'string' || typeof node === 'number') return String(node)
  if (Array.isArray(node)) return node.map(textOf).join('')
  if (isValidElement<{ children?: ReactNode }>(node)) return textOf(node.props.children)
  return ''
}

/** Designed dropdown (UI SDK Select) in Floor's theme. `""` is a valid option value. */
function Select({
  value,
  onValueChange,
  options,
  id,
  placeholder,
  disabled,
  className,
  pill = false,
  'aria-label': ariaLabel,
}: {
  value: string
  onValueChange: (value: string) => void
  options: SelectOption[]
  id?: string
  placeholder?: string
  disabled?: boolean
  className?: string
  /** Pill-shaped and a little shorter, for a list's toolbar beside its search field. */
  pill?: boolean
  'aria-label'?: string
}) {
  // "" is a real choice only when an option has it; otherwise it means nothing chosen yet.
  const emptyIsOption = options.some((o) => o.value === '')
  const key = (v: string) => (v === '' ? EMPTY : v)
  const selected = value === '' && !emptyIsOption ? null : key(value)
  const items = options.map((o) => ({ value: key(o.value), label: textOf(o.label) || o.value, disabled: o.disabled }))
  const chosen = options.find((o) => key(o.value) === selected)
  return (
    <SelectPrimitive
      items={items}
      value={selected}
      onValueChange={(v) => onValueChange(typeof v === 'string' ? (v === EMPTY ? '' : v) : '')}
      placeholder={placeholder}
      disabled={disabled}
    >
      <SelectTrigger
        id={id}
        aria-label={ariaLabel}
        className={cn(
          'inline-flex min-h-9 cursor-pointer items-center justify-between gap-2 rounded-md border border-input bg-field px-3 py-1.5 text-left whitespace-nowrap text-heading data-placeholder:text-faint hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-60 data-disabled:cursor-not-allowed data-disabled:opacity-60 data-open:border-brand',
          pill && 'min-h-8 rounded-full border-border py-1 pr-2.5 pl-3.5 text-[13px]',
          className,
        )}
      >
        <SelectValue className="truncate">{(state) => (state.placeholder ? (placeholder ?? '') : (chosen?.label ?? state.label))}</SelectValue>
        <ChevronDownIcon className="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
      </SelectTrigger>
      <SelectContent
        alignItemWithTrigger={false}
        sideOffset={4}
        className="max-h-[min(320px,var(--available-height))] min-w-(--anchor-width) overflow-x-hidden overflow-y-auto rounded-[10px] border border-border bg-popover p-1 shadow-float data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95 data-[side=bottom]:slide-in-from-top-1"
      >
        {options.map((o) => (
          <SelectItem
            key={o.value}
            value={key(o.value)}
            label={textOf(o.label) || o.value}
            disabled={o.disabled}
            className="relative flex cursor-pointer items-center rounded-md py-1.5 pr-8 pl-2.5 text-heading outline-none select-none data-disabled:pointer-events-none data-disabled:opacity-50 data-highlighted:bg-active data-[selected]:font-medium"
          >
            <SelectItemText>{typeof o.label === 'string' ? o.label : () => o.label}</SelectItemText>
            <SelectItemIndicator className="absolute right-2.5 inline-flex">
              <CheckIcon className="size-4 text-brand" aria-hidden="true" />
            </SelectItemIndicator>
          </SelectItem>
        ))}
      </SelectContent>
    </SelectPrimitive>
  )
}

export { Select }
