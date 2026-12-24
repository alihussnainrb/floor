import { route } from '@usefloor/functions'

export const POST = route({ device: true }, async (c, cx) => {
  await cx.mqtt.publish(`${cx.device()}/ack`, { rest: c.req.path })
  return c.json({ device: cx.device(), org: cx.user().org ?? null })
})
