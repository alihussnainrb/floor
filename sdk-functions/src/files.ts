// From modules to an app: what the generated entry calls with the files under api/, on/ and jobs/.

import type { AppParts, EventEntry, RouteEntry } from './app.js'
import { METHODS } from './app.js'
import type { Channel } from './define.js'
import { isEventDef, isRouteDef } from './define.js'
import type { Permissions } from './access.js'

export interface FileModules {
  routes: { file: string; path: string; mod: Record<string, unknown> }[]
  events: { file: string; name: string; mod: Record<string, unknown> }[]
  permissions?: Record<string, unknown>
  channels?: Record<string, unknown>
  limits?: AppParts['limits']
}

export function fromFiles(f: FileModules): AppParts {
  const routes: RouteEntry[] = []
  for (const r of f.routes) {
    let any = false
    for (const [name, v] of Object.entries(r.mod)) {
      if ((METHODS as readonly string[]).includes(name)) {
        if (!isRouteDef(v)) throw new Error(`${r.file}: ${name} doesn't say who may call it; wrap it in route({ ... }, handler)`)
        routes.push({ method: name, path: r.path, def: v, file: r.file })
        any = true
      } else if (isRouteDef(v)) {
        throw new Error(`${r.file}: export the route as GET, POST, PUT, PATCH or DELETE, not ${name}`)
      } else if (isEventDef(v)) {
        throw new Error(`${r.file}: an event handler belongs under on/ or jobs/, not api/`)
      }
    }
    if (!any) throw new Error(`${r.file}: exports no route (export const GET = route({ ... }, handler))`)
  }
  const events: EventEntry[] = []
  for (const e of f.events) {
    const def = e.mod.default
    if (isRouteDef(def) || Object.values(e.mod).some(isRouteDef)) throw new Error(`${e.file}: a route belongs under api/, not here`)
    if (!isEventDef(def)) throw new Error(`${e.file}: export default mqtt(...), device(...), job(...), cron(...) or event(...)`)
    events.push({ name: e.name, def, file: e.file })
  }
  const permissions = (f.permissions?.default ?? {}) as Permissions
  const channels = Object.values(f.channels ?? {}).filter(
    (v): v is Channel => !!v && typeof v === 'object' && typeof (v as Channel).name === 'string',
  )
  return { routes, events, permissions, channels, limits: f.limits }
}
