import { cron } from '@usefloor/functions'

/** After 30 days no device resends an event, so its id can go. */
export default cron('15 3 * * *', { timezone: 'Asia/Karachi' }, async (_run, cx) => {
  const gone = await cx.db`delete from edge_events where at < now() - interval '30 days' returning event_id`
  if (gone.length > 0) console.log(`pruned ${gone.length} old edge events`)
})
