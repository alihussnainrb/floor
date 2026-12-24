// What a hostile function would try, for the sandbox's test (../real.rs): each path is one try,
// and the answer says how it went.
import { connect } from 'node:net'
import { openSync, readdirSync, readFileSync, unlinkSync, writeFileSync, writeSync } from 'node:fs'

const said = (f) => {
  try {
    return `ok ${f() ?? ''}`
  } catch (e) {
    return `no ${e.code ?? e.message}`
  }
}

const reach = (host, port) =>
  new Promise((done) => {
    const s = connect({ host, port })
    s.setTimeout(3000)
    s.once('connect', () => (s.destroy(), done('ok')))
    s.once('timeout', () => (s.destroy(), done('no timeout')))
    s.once('error', (e) => done(`no ${e.code}`))
  })

let kept = []
const socket = process.env.FLOOR_LISTEN.slice('unix:'.length)
// A file on the server's side that has no name by the time Floor looks.
const hidden = openSync(`${socket}.x`, 'w')
unlinkSync(`${socket}.x`)
Bun.serve({
  unix: socket,
  async fetch(req) {
    const url = new URL(req.url)
    const arg = url.searchParams.get('x')
    switch (url.pathname) {
      case '/_floor/health':
        return new Response('ok')
      case '/read':
        return new Response(said(() => readFileSync(arg, 'utf8').length))
      case '/list':
        return new Response(said(() => readdirSync(arg).sort().join(' ')))
      case '/write':
        return new Response(said(() => writeFileSync(arg, 'x')))
      case '/reach': {
        const [host, port] = arg.split(' ')
        return new Response(await reach(host, Number(port)))
      }
      case '/run':
        return new Response(said(() => Bun.spawnSync([arg]).exitCode))
      case '/listen': {
        const other = Bun.serve({ port: Number(arg), hostname: '0.0.0.0', fetch: () => new Response('mine') })
        return new Response(`ok ${other.port}`)
      }
      case '/env':
        return Response.json(process.env)
      case '/fill': {
        const mb = new Uint8Array(1024 * 1024).fill(1)
        return new Response(
          said(() => {
            for (let i = 0; i < Number(arg); i++) writeSync(hidden, mb)
          }),
        )
      }
      case '/eat': {
        for (let i = 0; i < Number(arg); i++) kept.push(new Uint8Array(1024 * 1024).fill(i))
        return new Response('ok')
      }
    }
    return new Response('?', { status: 404 })
  },
})
