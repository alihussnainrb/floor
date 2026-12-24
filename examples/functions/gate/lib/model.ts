/** A plate read from a gate's camera, as its device publishes it. */
export interface PlateEvent {
  event_id: string
  lane_id: number
  plate: string
}

export interface Lane {
  id: number
  organization: string
  direction: 'in' | 'out'
  device: string
}

export interface Vehicle {
  id: number
  allowed: boolean
  owner_email: string | null
}

export interface Visit {
  id: number
  lane_id: number
  plate: string
  status: string
  entry_at: string | null
  exit_at: string | null
}

/** `LEB-4821` and `leb 4821` are one vehicle: `LEB4821`. */
export function loose(plate: string): string {
  return plate.replace(/[^a-z0-9]/gi, '').toUpperCase()
}
