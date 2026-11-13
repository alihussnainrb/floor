import type { CameraStatus } from '@/lib/api'

export const cameraStatus: Record<
  CameraStatus,
  { label: string; tone: 'success' | 'warning' | 'danger' | 'neutral' | 'info' }
> = {
  live: { label: 'Live', tone: 'success' },
  weak: { label: 'Weak signal', tone: 'warning' },
  starting: { label: 'Starting', tone: 'info' },
  offline: { label: 'Offline', tone: 'danger' },
  idle: { label: 'Idle', tone: 'neutral' },
}

/** `620 kbps`, `1.9 Mbps`. */
export function formatKbps(kbps: number) {
  return kbps >= 1000 ? `${(kbps / 1000).toFixed(1)} Mbps` : `${kbps} kbps`
}
