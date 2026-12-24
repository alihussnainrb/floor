// Writes beside Floor's sockets and stays: it's refused and ended (../real.rs).
import { writeFileSync } from 'node:fs'

writeFileSync(`${process.env.FLOOR_LISTEN.slice('unix:'.length)}.x`, 'x')
setInterval(() => {}, 1000)
