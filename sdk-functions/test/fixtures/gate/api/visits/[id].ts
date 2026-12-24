import { notFound, route } from '@usefloor/functions'

export const GET = route({ signedIn: true }, (c) => {
  const id = c.req.param('id')
  if (id === '404') throw notFound('no such visit')
  return c.json({ id })
})
