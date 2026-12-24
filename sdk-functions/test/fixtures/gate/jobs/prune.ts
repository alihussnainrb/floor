import { cron } from '@usefloor/functions'

export default cron('15 3 * * *', { timezone: 'Asia/Karachi' }, async (run, cx) => {
  await cx.kv.set('pruned', run.name)
})
