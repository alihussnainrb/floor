import { badRequest, mqtt, type Sql } from '@usefloor/functions'
import { lanes } from '../../channels'
import { type Lane, type PlateEvent, type Vehicle, loose } from '../../lib/model'

/** A plate read: a visit, the decision, the barrier, the lane card, the receipt. */
export default mqtt('+/events', async (m, cx) => {
  const e = m.json<PlateEvent>()

  const now = await cx.db.begin(async (tx) => {
    const [lane] = await tx<Lane>`select * from lanes where id = ${e.lane_id}`
    if (!lane) throw badRequest(`lane ${e.lane_id} doesn't exist`)
    if (lane.device !== m.device) throw badRequest(`lane ${lane.id} isn't on ${m.device}`)
    const [vehicle] = await tx<Vehicle>`
      select id, allowed, owner_email from vehicles
      where organization = ${lane.organization} and plate_loose = ${loose(e.plate)}`

    await tx`insert into edge_events (event_id) values (${e.event_id}) on conflict do nothing`
    const [event] = await tx<{ visit_id: number | null; done_at: Date | null }>`
      select visit_id, done_at from edge_events where event_id = ${e.event_id} for update`
    if (event!.done_at) return null // seen before
    // A try that failed after this transaction already has its visit.
    const visit = event!.visit_id ?? (await visited(tx, lane, e.plate, vehicle?.id ?? null))
    await tx`update edge_events set visit_id = ${visit} where event_id = ${e.event_id}`
    return { lane, visit, vehicle }
  })
  if (!now) return

  // What a transaction can't take back comes after it. If any of it fails, Floor delivers the
  // event again and it goes on from here.
  const { lane, visit, vehicle } = now
  const action = vehicle?.allowed ? 'open' : 'deny'
  if (action === 'open') await cx.mqtt.publish(`${lane.device}/barrier`, { lane: lane.id, open: true })
  await cx.realtime.publish(lanes, { lane: lane.id, plate: e.plate, action, visit }, { org: lane.organization })
  if (lane.direction === 'out' && vehicle?.owner_email) {
    await cx.queue('receipts').add({ visit, to: vehicle.owner_email })
  }
  await cx.db`update edge_events set done_at = now() where event_id = ${e.event_id}`
})

/** Opens a visit on the way in, closes it on the way out; its id. */
async function visited(tx: Sql, lane: Lane, plate: string, vehicle: number | null): Promise<number> {
  if (lane.direction === 'out') {
    const [closed] = await tx<{ id: number }>`
      update visits set status = 'done', exit_at = now()
      where id = (
        select id from visits where vehicle_id = ${vehicle} and exit_at is null
        order by id desc limit 1 for update)
      returning id`
    if (closed) return closed.id
  }
  const inside = lane.direction === 'in'
  const [made] = await tx<{ id: number }>`
    insert into visits (organization, lane_id, vehicle_id, plate, status, entry_at, exit_at)
    values (${lane.organization}, ${lane.id}, ${vehicle}, ${plate}, ${inside ? 'inside' : 'exit_only'},
      ${inside ? new Date() : null}, ${inside ? null : new Date()})
    returning id`
  return made!.id
}
