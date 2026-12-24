import { route } from '@usefloor/functions'
import type { Visit } from '../../lib/model'

/** The caller's organization's visits, newest first. */
export const GET = route({ can: 'visits:read' }, async (c, cx) => {
  const before = Number(c.req.query('before')) || null
  const limit = Math.min(Math.max(Number(c.req.query('limit')) || 50, 1), 200)
  const items = await cx.db<Visit>`
    select id, lane_id, plate, status, entry_at, exit_at from visits
    where organization = ${cx.org()} and (${before}::int is null or id < ${before}::int)
    order by id desc limit ${limit}`
  return c.json({ items, next: items.length === limit ? items.at(-1)!.id : null })
})
