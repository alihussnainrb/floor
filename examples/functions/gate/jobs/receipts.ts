import { job, notFound } from '@usefloor/functions'
import type { Visit } from '../lib/model'

/** A receipt for a finished visit. A failure is retried by the queue. */
export default job<{ visit: number; to: string }>({ queue: 'receipts', concurrency: 2 }, async (j, cx) => {
  const [visit] = await cx.db<Visit>`select * from visits where id = ${j.payload.visit}`
  if (!visit) throw notFound(`visit ${j.payload.visit} is gone`)
  // Once per visit, however often the job runs.
  const mine = await cx.kv.cas(`receipt:${visit.id}`, null, { to: j.payload.to }, { ttlSecs: 7 * 86400 })
  if (!mine) return
  console.log(`receipt for visit ${visit.id}: ${visit.plate}`)
})
