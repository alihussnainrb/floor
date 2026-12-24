import { Alert } from '@/components/ui/alert'
import type { Device } from '@/lib/api'
import { formatAgo } from '@/lib/utils'

const DAY = 24 * 60 * 60 * 1000

const recent = (at: string | null | undefined) => !!at && Date.now() - Date.parse(at) < DAY

/** Says when a device sent faster than Floor takes messages from one device, for a day after. */
export function TooFast({ device: d }: { device: Device }) {
  const slowed = recent(d.slowed_at)
  const dropped = recent(d.dropped_at)
  if (!slowed && !dropped) return null
  const total = d.dropped_messages ?? 0
  return (
    <Alert tone={dropped ? 'warning' : 'info'}>
      <p className="m-0">
        <strong>It sends messages faster than Floor takes them.</strong>{' '}
        {slowed ? `Floor made it wait, last ${formatAgo(d.slowed_at!)}: those messages arrive late, and none is lost. ` : null}
        {dropped
          ? `Messages sent at QoS 0 aren't kept: ${total.toLocaleString()} ${total === 1 ? 'has' : 'have'} been dropped so far, the last ${formatAgo(d.dropped_at!)}. `
          : null}
        <a href="https://usefloor.dev/docs/services/devices-and-mqtt#how-fast-a-device-may-send" target="_blank" rel="noreferrer">
          How fast a device may send
        </a>
      </p>
    </Alert>
  )
}
