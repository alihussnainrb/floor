import {
  Combobox as ComboboxPrimitive,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxItemIndicator,
  ComboboxList,
} from '@ui-sdk/react/combobox'
import { CheckIcon, ChevronsUpDownIcon } from 'lucide-react'

import { cn } from '@/lib/utils'

export interface ComboboxOption {
  value: string
  label: string
  /** A second line of context beside the label, found by typing too: a device's site. */
  hint?: string
}

/** A field that finds one choice in a long list as you type (UI SDK Combobox), in Floor's theme. */
function Combobox({
  id,
  value,
  onValueChange,
  options,
  placeholder,
  empty = 'Nothing matches.',
  mono = false,
  disabled,
  invalid,
  onSearch,
}: {
  id: string
  value: string
  onValueChange: (value: string) => void
  options: ComboboxOption[]
  placeholder?: string
  empty?: string
  mono?: boolean
  disabled?: boolean
  invalid?: boolean
  /** The server does the finding: called with what's typed, and `options` are its answers. */
  onSearch?: (query: string) => void
}) {
  return (
    <ComboboxPrimitive
      itemToLabel={(v) => options.find((o) => o.value === v)?.label ?? String(v)}
      value={value || null}
      onValueChange={(v) => onValueChange(typeof v === 'string' ? v : '')}
      disabled={disabled}
      filter={onSearch ? false : undefined}
      onQueryChange={onSearch ? (q, details) => (details.composing ? undefined : onSearch(q)) : undefined}
    >
      <span className="relative">
        <ComboboxInput
          id={id}
          placeholder={placeholder}
          aria-invalid={invalid || undefined}
          className={cn(
            'w-full min-w-0 rounded-md border border-input bg-field py-[8px] pr-9 pl-3 text-heading transition-colors placeholder:font-sans placeholder:text-faint hover:border-[color-mix(in_oklab,var(--input)_60%,var(--ink)_15%)] focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-60 aria-invalid:border-destructive',
            mono && 'font-mono text-[13.5px]',
          )}
        />
        <ChevronsUpDownIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 right-3 size-3.5 -translate-y-1/2 text-faint" />
      </span>
      <ComboboxContent
        sideOffset={4}
        className="max-h-[min(280px,var(--available-height))] w-(--anchor-width) min-w-[240px] overflow-x-hidden overflow-y-auto rounded-[10px] border border-border bg-popover p-1 shadow-float data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0"
      >
        <ComboboxEmpty className="px-2.5 py-2 text-[13.5px] empty:hidden text-muted-foreground">{empty}</ComboboxEmpty>
        <ComboboxList>
          {options.map((o) => (
            <ComboboxItem
              key={o.value}
              value={o.value}
              label={o.label}
              keywords={o.hint ? [o.hint] : undefined}
              className="relative flex cursor-pointer items-baseline gap-2.5 rounded-md py-1.5 pr-8 pl-2.5 text-heading outline-none select-none data-highlighted:bg-active"
            >
              <span className={cn('shrink-0', mono && 'font-mono text-[13px]')}>{o.label}</span>
              {o.hint ? <span className="truncate text-[13px] text-muted-foreground">{o.hint}</span> : null}
              <ComboboxItemIndicator className="absolute top-1/2 right-2.5 inline-flex -translate-y-1/2">
                <CheckIcon className="size-4 text-brand" aria-hidden="true" />
              </ComboboxItemIndicator>
            </ComboboxItem>
          ))}
        </ComboboxList>
      </ComboboxContent>
    </ComboboxPrimitive>
  )
}

export { Combobox }
