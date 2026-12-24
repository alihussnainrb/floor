import { device } from '@usefloor/functions'

export default device(['online', 'offline'], async (ev, cx) => {
  await cx.kv.set(`presence:${ev.device}`, ev.event)
})
