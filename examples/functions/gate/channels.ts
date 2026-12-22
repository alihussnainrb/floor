import { channel } from '@usefloor/functions'

/** What the dashboards' lane cards show. */
export interface LaneCard {
  lane: number
  plate: string
  action: 'open' | 'deny'
  visit: number
}

export const lanes = channel<LaneCard>('lanes', { roles: ['admin', 'guard'], org: true })
