import { Badge } from '@/components/ui/badge'
import { Switch } from '@/components/ui/switch'

/** Whether a row on the Variables and secrets page holds a secret or a plain variable. */
export function KindBadge({ secret }: { secret: boolean }) {
  return secret ? <Badge tone="brand">Secret</Badge> : <Badge>Variable</Badge>
}

/** What a row shows in its Value column: the value itself, or that it's a secret. */
export function ShownValue({ secret, value }: { secret: boolean; value?: string | null }) {
  return secret ? (
    <span className="text-muted-foreground">Secret, can&apos;t be shown</span>
  ) : (
    <span className="font-mono break-all">{value ?? ''}</span>
  )
}

/** The add/change dialogs' switch: on keeps the value encrypted and unreadable here. */
export function SecureSwitch({
  checked,
  onCheckedChange,
}: {
  checked: boolean
  onCheckedChange: (on: boolean) => void
}) {
  return (
    <label className="flex items-center gap-3 text-[14px]">
      <Switch checked={checked} onCheckedChange={onCheckedChange} />
      <span>
        <span className="font-medium text-heading">Secure</span>
        <span className="block text-muted-foreground">
          {checked
            ? "Encrypted, and can't be shown again after saving."
            : 'A plain value, shown in the list. Turn on for keys and passwords.'}
        </span>
      </span>
    </label>
  )
}
