import { notFound, route } from '@usefloor/functions'
import type { Visit } from '../../lib/model'

export const GET = route({ can: 'visits:read' }, async (c, cx) => {
  const [visit] = await cx.db<Visit>`
    select id, lane_id, plate, status, entry_at, exit_at from visits
    where id = ${Number(c.req.param('id')) || 0} and organization = ${cx.org()}`
  if (!visit) throw notFound('no such visit')
  return c.json(visit)
})
