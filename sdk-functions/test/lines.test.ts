import { expect, test } from 'bun:test'
import { during, markLines } from '../src/lines.js'

const ID = '01a2b238-da00-7000-8000-000000000001'
const call = (id = ID) => new Request('http://function/api/x', { headers: { 'x-floor-call': id } })

function printer() {
  const said: string[] = []
  const print = (...a: unknown[]) => void said.push(a.map(String).join(' '))
  const to = { log: print, info: print, debug: print, warn: print, error: print }
  markLines(to)
  return { to, said }
}

test('a line says which call it is from, also after waiting and in a timer', async () => {
  const { to, said } = printer()
  to.log('before')
  const both = ['01', '02'].map((n) =>
    during(call(ID.slice(0, -2) + n), async () => {
      await Bun.sleep(5)
      to.warn(`lane ${n}`)
      await new Promise<void>((done) => setTimeout(() => (to.log('later', n), done()), 1))
    }),
  )
  await Promise.all(both)
  to.log('after')
  const mark = (n: string, level: string) => `\x1e${ID.slice(0, -2)}${n} ${level}\x1e`
  expect(said.sort()).toEqual(
    [
      'before',
      `${mark('01', 'warn')}lane 01`,
      `${mark('02', 'warn')}lane 02`,
      `${mark('01', 'info')}later 01`,
      `${mark('02', 'info')}later 02`,
      'after',
    ].sort(),
  )
})

test('every line of a text is marked, and values print as console prints them', () => {
  const { to, said } = printer()
  during(call(), () => {
    to.error('it failed:', { lane: 2 })
    to.log('%d of %s', 3, 'lanes')
    to.log('100%')
    to.error('one\ntwo')
  })
  const [error, info] = [`\x1e${ID} error\x1e`, `\x1e${ID} info\x1e`]
  expect(said).toEqual([
    `${error}it failed: {\n${error}  lane: 2,\n${error}}`,
    `${info}3 of lanes`,
    `${info}100%`,
    `${error}one\n${error}two`,
  ])
})

test('an id that Floor would not give marks nothing', () => {
  const { to, said } = printer()
  during(call('visits'), () => to.log('plain'))
  during(new Request('http://function/'), () => to.log('plain'))
  expect(said).toEqual(['plain', 'plain'])
})
