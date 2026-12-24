// A function whose start Floor gives up on, for ../real.rs: it leaves a file beside its socket.
import { writeFileSync } from 'node:fs'

writeFileSync(`${process.env.FLOOR_LISTEN.slice('unix:'.length)}.x`, '')
setInterval(() => {}, 1000)
