import { Badge } from '@/components/ui/badge'
import type { Device } from '@/lib/api'
import { formatDuration, secondsSince } from '@/lib/utils'

/** `9F:2A:6C:…:E1:C4`, as on device labels. */
export function shortFingerprint(fp: string) {
  const parts = fp.split(':')
  return parts.length > 5 ? `${parts.slice(0, 3).join(':')}:…:${parts.slice(-2).join(':')}` : fp
}

/** Approval state, then presence for active devices: Online, Offline 23 min, Never connected. */
export function DeviceStatusBadge({ device, detail }: { device: Device; detail?: boolean }) {
  if (device.status === 'pending') return <Badge tone="brand">Waiting for approval</Badge>
  if (device.status === 'revoked') return <Badge tone="neutral">Revoked</Badge>
  if (device.online) {
    return (
      <Badge tone="success">
        Online
        {detail && device.last_seen_at ? ` · ${formatDuration(secondsSince(device.last_seen_at))} ago` : ''}
      </Badge>
    )
  }
  if (!device.last_seen_at) return <Badge tone="neutral">Never connected</Badge>
  return <Badge tone="warning">Offline {formatDuration(secondsSince(device.last_seen_at))}</Badge>
}

export function site(device: Device) {
  const s = device.labels.site
  return typeof s === 'string' && s ? s : null
}
