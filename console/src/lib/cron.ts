// Cron expressions in words, for the common shapes ("Every 5 min", "Daily 02:15",
// "Weekdays 08:00", "Sundays 04:00"). Anything else is shown as written.

const DAYS = ['Sundays', 'Mondays', 'Tuesdays', 'Wednesdays', 'Thursdays', 'Fridays', 'Saturdays']
const DAY_NAMES: Record<string, number> = { SUN: 0, MON: 1, TUE: 2, WED: 3, THU: 4, FRI: 5, SAT: 6 }

const isNum = (s: string) => /^\d+$/.test(s)
const pad = (n: string) => n.padStart(2, '0')

function dayOfWeek(field: string): string | null {
  const f = field.toUpperCase()
  if (f === '1-5' || f === 'MON-FRI') return 'Weekdays'
  if (f === '0,6' || f === '6,0' || f === 'SAT,SUN' || f === 'SUN,SAT') return 'Weekends'
  const n = isNum(f) ? Number(f) % 7 : DAY_NAMES[f]
  return n === undefined ? null : DAYS[n]
}

export function describeCron(expr: string): string {
  const s = expr.trim()
  const nick: Record<string, string> = {
    '@yearly': 'Yearly',
    '@annually': 'Yearly',
    '@monthly': 'Monthly',
    '@weekly': 'Weekly',
    '@daily': 'Daily 00:00',
    '@midnight': 'Daily 00:00',
    '@hourly': 'Every hour',
  }
  if (nick[s.toLowerCase()]) return nick[s.toLowerCase()]
  const f = s.split(/\s+/)
  if (f.length !== 5) return s
  const [min, hour, dom, mon, dow] = f
  const everyDay = dom === '*' && mon === '*'
  if (!everyDay) {
    if (isNum(min) && isNum(hour) && isNum(dom) && mon === '*' && dow === '*') {
      return `Monthly on day ${dom}, ${pad(hour)}:${pad(min)}`
    }
    return s
  }
  if (min === '*' && hour === '*' && dow === '*') return 'Every minute'
  const step = /^\*\/(\d+)$/.exec(min)
  if (step && hour === '*' && dow === '*') return `Every ${step[1]} min`
  if (isNum(min) && hour === '*' && dow === '*') return min === '0' ? 'Every hour' : `Hourly at :${pad(min)}`
  const hourStep = /^\*\/(\d+)$/.exec(hour)
  if (isNum(min) && hourStep && dow === '*') return `Every ${hourStep[1]} hours at :${pad(min)}`
  if (isNum(min) && isNum(hour)) {
    const at = `${pad(hour)}:${pad(min)}`
    if (dow === '*') return `Daily ${at}`
    const days = dayOfWeek(dow)
    if (days) return `${days} ${at}`
  }
  return s
}
