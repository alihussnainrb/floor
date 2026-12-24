import { route } from '@usefloor/functions'

export const GET = route({ public: true }, (c, cx) => c.json({ ok: true, project: cx.project, signedIn: !!cx.maybeUser() }))
