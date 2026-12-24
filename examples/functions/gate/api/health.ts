import { route } from '@usefloor/functions'

export const GET = route({ public: true }, async (c, cx) => {
  await cx.db`select 1`
  return c.json({ ok: true })
})
