// What a gate dashboard does with the generated client: every call, channel and permission is
// typed from the Rust backend, so a renamed field or route fails `tsc` here.
import { ApiError, api, can, channels, configure, listen, type Realtime, type Visit } from './floor.gen'
import { VisitSchema } from './floor.zod'

configure({ token: () => localStorage.getItem('floor-token') })

export async function latestPlates(): Promise<string[]> {
  const page = await api.visits.get({ limit: 20 })
  return page.items.map((v: Visit) => v.plate)
}

export async function describeVisit(id: number): Promise<string> {
  const v = await api.visits.$id.get(id)
  return `${v.plate}: ${v.status}${v.exit_ms ? ' (out)' : ''}`
}

export async function register(plate: string): Promise<number> {
  const vehicle = await api.vehicles.post({ plate })
  return vehicle.id
}

export async function openLane(lane: number): Promise<string> {
  const { command } = await api.gates.$lane.open.post(lane)
  return command
}

export function watchLanes(realtime: Realtime, onCard: (plate: string, action: string) => void) {
  return listen(realtime, channels.lanes, (card) => onCard(card.plate, card.action))
}

export function mayOpen(user: { roles: string[] }): boolean {
  return can(user, 'gates:open')
}

export function checked(x: unknown): Visit {
  return VisitSchema.parse(x)
}

export function isForbidden(e: unknown): boolean {
  return e instanceof ApiError && e.status === 403
}

export async function health(): Promise<string> {
  return api.health.get()
}

// @ts-expect-error: there's no gates:close permission
can({ roles: [] }, 'gates:close')
