import { SearchIcon } from 'lucide-react'
import type * as React from 'react'

import { Input } from '@/components/ui/input'
import { cn } from '@/lib/utils'

/**
 * The search field in a list's toolbar: a pill with its icon. `className` sizes it (it takes the
 * room there is, up to 320px, and a phone's whole line). `/` puts the cursor in the page's first.
 */
function SearchInput({
  'aria-label': label,
  className,
  mono = false,
  ...props
}: Omit<React.ComponentProps<typeof Input>, 'type'> & { 'aria-label': string; mono?: boolean }) {
  return (
    <span className={cn('relative min-w-0 flex-[1_1_220px] sm:max-w-[320px]', className)}>
      <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-faint" />
      <Input type="search" aria-label={label} className={cn('h-8 rounded-full py-0 pr-3 pl-8.5 text-[13.5px]', mono && 'font-mono text-[13px]')} {...props} />
    </span>
  )
}

export { SearchInput }
