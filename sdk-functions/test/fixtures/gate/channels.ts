import { channel } from '@usefloor/functions'

export interface LaneCard {
  lane: string
  plate: string
}

export const lanes = channel<LaneCard>('lanes', { roles: ['admin', 'guard'], org: true })
export const open = channel('open')
