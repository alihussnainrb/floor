import { Badge } from '@/components/ui/badge'
import type { Device } from '@/lib/api'

/** `9F:2A:6C:…:E1:C4`, as on device labels. */
export function shortFingerprint(fp: string) {
  const parts = fp.split(':')
  return parts.length > 5 ? `${parts.slice(0, 3).join(':')}:…:${parts.slice(-2).join(':')}` : fp
}

export function DeviceStatusBadge({ device }: { device: Device }) {
  if (device.status === 'pending') return <Badge tone="brand">Waiting for approval</Badge>
  if (device.status === 'revoked') return <Badge tone="neutral">Revoked</Badge>
  return <Badge tone="success">Active</Badge>
}

export function site(device: Device) {
  const s = device.labels.site
  return typeof s === 'string' && s ? s : null
}
