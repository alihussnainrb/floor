#!/usr/bin/env bun
// floor-functions build [dir]   bundle api/, on/, jobs/ into dist/server.js and write .floor/manifest.json
// floor-functions start [dir]   run the built bundle (FLOOR_LISTEN, default 127.0.0.1:7800)
import { build } from '../src/build.js'

const [cmd, dir = '.'] = process.argv.slice(2)
if (cmd === 'build') {
  try {
    const { manifest } = await build(dir)
    console.log(`built dist/server.js: ${manifest.routes.length} routes, ${manifest.events.length} event handlers`)
  } catch (e) {
    console.error(`error: ${(e as Error).message}`)
    process.exit(1)
  }
} else if (cmd === 'start') {
  const p = Bun.spawn(['bun', `${dir}/dist/server.js`], { stdio: ['inherit', 'inherit', 'inherit'] })
  process.exit(await p.exited)
} else {
  console.error('usage: floor-functions build [dir] | start [dir]')
  process.exit(2)
}
