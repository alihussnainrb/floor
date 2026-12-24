import { HttpError, mqtt } from '@usefloor/functions'
import { lanes } from '../../channels'

export default mqtt('+/events', async (m, cx) => {
  const ev = m.json<{ lane: string; plate: string; bad?: boolean; flaky?: boolean }>()
  if (ev.bad) throw new HttpError(422, 'bad_event', 'no lane')
  if (ev.flaky && cx.event!.attempt < 2) throw new Error('database blinked')
  if (!(await cx.kv.cas(`seen:${cx.event!.id}`, null, true, { ttlSecs: 3600 }))) return
  await cx.realtime.publish(lanes, { lane: ev.lane, plate: ev.plate }, { org: m.org })
  await cx.devices.command(m.device, 'open_gate', { lane: ev.lane })
})
