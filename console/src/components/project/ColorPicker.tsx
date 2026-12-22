import { CheckIcon } from 'lucide-react'

import { PROJECT_COLORS } from '@/lib/colors'
import { cn } from '@/lib/utils'

/**
 * A project's colour, from the ones Floor offers. A colour set some other way (the API, or an
 * older palette) shows first, so what's picked is always on the row.
 */
export function ColorPicker({
  labelId,
  value,
  onChange,
  disabled,
}: {
  /** The id of the text that names it. */
  labelId: string
  value: string
  onChange: (color: string) => void
  disabled?: boolean
}) {
  const now = value.toLowerCase()
  const colors = PROJECT_COLORS.some((c) => c.value === now) ? PROJECT_COLORS : [{ value: now, label: 'Its own colour' }, ...PROJECT_COLORS]
  return (
    <div role="radiogroup" aria-labelledby={labelId} className="flex flex-wrap items-center gap-2.5 py-[3px]">
      {colors.map((c) => {
        const on = c.value === now
        return (
          <button
            key={c.value}
            type="button"
            role="radio"
            aria-checked={on}
            aria-label={c.label}
            disabled={disabled}
            onClick={() => !on && onChange(c.value)}
            className={cn(
              'relative flex size-7 cursor-pointer items-center justify-center rounded-[8px] text-white transition-shadow after:absolute after:-inset-1.5',
              on && 'ring-2 ring-offset-2 ring-offset-card',
            )}
            style={{ background: c.value, ['--tw-ring-color' as string]: c.value }}
          >
            {on ? <CheckIcon className="size-3.5" aria-hidden="true" /> : null}
          </button>
        )
      })}
    </div>
  )
}
