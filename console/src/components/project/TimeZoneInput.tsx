import { useId } from 'react'

import { Input } from '@/components/ui/input'
import { timeZones } from '@/lib/utils'

/** An IANA time zone, typed or picked from the browser's list of them. */
export function TimeZoneInput({
  id,
  value,
  onChange,
}: {
  id: string
  value: string
  onChange: (zone: string) => void
}) {
  const list = useId()
  return (
    <>
      <Input id={id} list={list} value={value} onChange={(e) => onChange(e.target.value)} autoComplete="off" spellCheck={false} />
      <datalist id={list}>
        {timeZones().map((z) => (
          <option key={z} value={z} />
        ))}
      </datalist>
    </>
  )
}
