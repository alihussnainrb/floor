import { route } from '@usefloor/functions'

export const GET = route({ can: 'visits:read' }, async (c, cx) => {
  const limit = await cx.kv.rateLimit(`visits:${cx.user().sub}`, { limit: 3, windowSecs: 60 })
  limit.check()
  return c.json({ org: cx.org(), visits: [] })
})

export const POST = route({ role: 'admin', body: '1kb', timeout: '1s' }, async (c, cx) => {
  const body = await c.req.json<{ plate: string; slow?: boolean }>()
  if (body.slow) await new Promise((r) => setTimeout(r, 1500))
  const n = await cx.kv.incr('visits:count')
  return c.json({ id: n, plate: body.plate }, 201)
})
