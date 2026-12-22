import { permissions } from '@usefloor/functions'

export default permissions({
  'visits:read': ['admin', 'guard'],
  'gates:open': ['admin', 'guard'],
})
