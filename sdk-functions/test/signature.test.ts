import { describe, expect, test } from 'bun:test'
import { signEvent, verifyEvent, SignatureError } from '../src/signature'

describe('event signatures', () => {
  const body = '{"topic":"gate/dev-1/events"}'

  test('a signature Floor made checks out', async () => {
    const t = Math.floor(Date.now() / 1000)
    await verifyEvent('whsec_a', await signEvent('whsec_a', t, body), body)
  })

  test('the same vector as webhooks: t.body under HMAC-SHA256', async () => {
    // Same construction as sdk-ts signWebhook, so floord signs both with one function.
    expect(await signEvent('whsec_test', 1700000000, '{}')).toBe(
      't=1700000000,v1=' +
        new Bun.CryptoHasher('sha256', 'whsec_test').update('1700000000.{}').digest('hex'),
    )
  })

  test('refuses another secret, a changed body, an old timestamp, and no header', async () => {
    const t = Math.floor(Date.now() / 1000)
    const sig = await signEvent('whsec_a', t, body)
    await expect(verifyEvent('whsec_b', sig, body)).rejects.toBeInstanceOf(SignatureError)
    await expect(verifyEvent('whsec_a', sig, body + ' ')).rejects.toThrow('does not match')
    await expect(verifyEvent('whsec_a', await signEvent('whsec_a', t - 600, body), body)).rejects.toThrow('too old')
    await expect(verifyEvent('whsec_a', null, body)).rejects.toThrow('no floor-signature')
    await expect(verifyEvent('', sig, body)).rejects.toThrow('FLOOR_EVENT_SECRET')
  })

  test('while a secret rotates, either v1 is enough', async () => {
    const t = Math.floor(Date.now() / 1000)
    const old = (await signEvent('whsec_old', t, body)).split(',')[1]
    const header = `${await signEvent('whsec_new', t, body)},${old}`
    await verifyEvent('whsec_old', header, body)
    await verifyEvent('whsec_new', header, body)
  })
})
