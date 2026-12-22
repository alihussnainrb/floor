import { describe, expect, test } from 'bun:test'
import { signEvent, verifyEvent, SignatureError, type SignedEvent } from '../src/signature'

describe('event signatures', () => {
  const event: SignedEvent = {
    id: 'evt_1',
    name: 'mqtt.events',
    type: 'mqtt.message',
    attempt: 1,
    body: '{"topic":"gate/dev-1/events"}',
  }
  const now = () => Math.floor(Date.now() / 1000)

  test('a signature Floor made checks out', async () => {
    await verifyEvent('whsec_a', await signEvent('whsec_a', now(), event), event)
  })

  test('the vector floord is tested against (crates/engine/src/functions/deliver.rs)', async () => {
    expect(await signEvent('whsec_test', 1700000000, event)).toBe(
      't=1700000000,v1=c5609865e695abb940b1e010f2cc5a19e97ba4cc98a4b79acb83c7bfcb616816',
    )
  })

  test('refuses another secret, an old timestamp, and no header', async () => {
    const sig = await signEvent('whsec_a', now(), event)
    await expect(verifyEvent('whsec_b', sig, event)).rejects.toBeInstanceOf(SignatureError)
    await expect(verifyEvent('whsec_a', await signEvent('whsec_a', now() - 600, event), event)).rejects.toThrow('too old')
    await expect(verifyEvent('whsec_a', null, event)).rejects.toThrow('no floor-signature')
    await expect(verifyEvent('', sig, event)).rejects.toThrow('FLOOR_EVENT_SECRET')
  })

  test('covers everything that says which event it is, not only the body', async () => {
    const sig = await signEvent('whsec_a', now(), event)
    const changes: Partial<SignedEvent>[] = [
      { body: event.body + ' ' },
      { id: 'evt_2' },
      { name: 'mqtt.other' },
      { type: 'mqtt.batch' },
      { attempt: 2 },
      // Moving text between fields changes the signature too.
      { type: 'mqtt.message\n1', attempt: '' },
    ]
    for (const c of changes) {
      await expect(verifyEvent('whsec_a', sig, { ...event, ...c })).rejects.toThrow('does not match')
    }
  })

  test('while a secret rotates, either v1 is enough', async () => {
    const t = now()
    const old = (await signEvent('whsec_old', t, event)).split(',')[1]
    const header = `${await signEvent('whsec_new', t, event)},${old}`
    await verifyEvent('whsec_old', header, event)
    await verifyEvent('whsec_new', header, event)
  })
})
