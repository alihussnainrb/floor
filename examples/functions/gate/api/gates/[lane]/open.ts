import { notFound, route } from '@usefloor/functions'
import type { Lane } from '../../../lib/model'

/** A guard's "Open" button. */
export const POST = route({ can: 'gates:open' }, async (c, cx) => {
  const [lane] = await cx.db<Lane>`
    select * from lanes where id = ${Number(c.req.param('lane')) || 0} and organization = ${cx.org()}`
  if (!lane) throw notFound('no such lane')
  ;(await cx.kv.rateLimit(`open:${lane.id}`, { limit: 10, windowSecs: 60 })).check()
  await cx.mqtt.publish(`${lane.device}/barrier`, { lane: lane.id, open: true, by: cx.user().sub })
  return c.json({ opened: true })
})
