import { mqtt } from '@usefloor/functions'

export default mqtt('+/telemetry/#', { batch: { max: 500, windowMs: 200 } }, async (msgs, cx) => {
  await cx.kv.incr('telemetry:messages', msgs.length)
})
