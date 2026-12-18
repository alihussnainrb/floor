// Usage (design: "Round 10 · Admin panel", Usage): what every team uses, added up, and by team.
// Per-team calls and messages come with billing's metering; until then the by-team table shows
// what Floor can already count per project (devices, database, files).

import { SearchIcon } from 'lucide-react'
import { useState } from 'react'
import { Link, useNavigate } from 'react-router'

import { Fact, PageWithRail, Rail, RailSection, Stat, Stats, TeamTile, scalar } from '@/components/admin/parts'
import { PageHeader } from '@/components/layout/PageHeader'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type AdminTeam, errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAdminSummary, useMetricInstant } from '@/lib/queries'
import { formatBytes, formatDate } from '@/lib/utils'

const NIC = 'device!~"lo|veth.*|docker.*|br-.*|cni.*|flannel.*|ifb.*"'

function compact(n: number | null) {
  if (n === null) return { value: '—', unit: undefined }
  if (n >= 1e9) return { value: (n / 1e9).toFixed(1), unit: 'B' }
  if (n >= 1e6) return { value: (n / 1e6).toFixed(1), unit: 'M' }
  if (n >= 1e4) return { value: Math.round(n / 1e3).toString(), unit: 'k' }
  return { value: Math.round(n).toLocaleString(), unit: undefined }
}

function bytes(n: number | null) {
  if (n === null) return { value: '—', unit: undefined }
  const [value, unit] = formatBytes(n).split(' ')
  return { value, unit }
}

type Sort = 'devices' | 'database' | 'files' | 'name'

const SORTS: Record<Sort, (a: AdminTeam, b: AdminTeam) => number> = {
  devices: (a, b) => b.devices - a.devices,
  database: (a, b) => b.database_bytes - a.database_bytes,
  files: (a, b) => b.file_bytes - a.file_bytes,
  name: (a, b) => a.name.localeCompare(b.name),
}

export function Usage() {
  const navigate = useNavigate()
  const summary = useAdminSummary(true)
  const [query, setQuery] = useState('')
  const [sort, setSort] = useState<Sort>('devices')
  const month = new Date()
  const days = Math.max(1, month.getDate())
  const range = `${days}d`
  const messages = scalar(useMetricInstant(`sum(increase(floor_mqtt_messages_in_total[${range}]))`).data)
  const calls = scalar(useMetricInstant(`sum(increase(floor_http_requests_total[${range}]))`).data)
  const out = scalar(useMetricInstant(`sum(increase(node_network_transmit_bytes_total{${NIC}}[${range}]))`).data)
  const tokens = scalar(useMetricInstant(`sum(increase(floor_ai_tokens_total[${range}]))`).data)
  const d = summary.data
  const teams = d?.teams ?? []
  const everything = d ? [...teams, d.unowned] : []
  const devices = everything.reduce((n, t) => n + t.devices, 0)
  const online = everything.reduce((n, t) => n + t.devices_online, 0)
  const database = everything.reduce((n, t) => n + t.database_bytes, 0)
  const files = everything.reduce((n, t) => n + t.file_bytes, 0)
  const projects = everything.reduce((n, t) => n + t.projects.length, 0)
  const q = query.trim().toLowerCase()
  const rows = teams.filter((t) => !q || t.name.toLowerCase().includes(q) || t.slug.includes(q)).sort(SORTS[sort])
  const monthName = new Intl.DateTimeFormat('en-GB', { month: 'long' }).format(month)
  const m = compact(messages)
  const c = compact(calls)
  const o = bytes(out)
  const db = bytes(d ? database : null)
  const f = bytes(d ? files : null)
  const ai = compact(tokens)

  return (
    <>
      <PageHeader title="Usage" description={`What every team used in ${monthName} so far, added up. A team's page shows its own numbers.`} />
      <PageWithRail
        rail={
          <Rail label="How it's counted">
            <RailSection title="How it's counted">
              <Fact label="Devices and storage">
                Counted per project now. Files are counted every 15 minutes{d?.files_counted_at ? `, last ${formatDate(d.files_counted_at)}` : ''}.
              </Fact>
              <Fact label="Messages, calls, data out">From floord's own readings since the 1st, for the whole machine.</Fact>
              <Fact label="Per team">Calls, messages and data out per team come with billing's metering.</Fact>
            </RailSection>
            <RailSection title="Where it lives">
              <Fact label="Projects">{d ? projects : '…'}</Fact>
              <Fact label="Teams">{d ? teams.length : '…'}</Fact>
              {d && d.unowned.projects.length ? <Fact label="In no team">{d.unowned.projects.length} made before teams</Fact> : null}
            </RailSection>
          </Rail>
        }
      >
        <Stats label="Devices and storage">
          <Stat label="Active devices" value={d ? devices.toLocaleString() : '…'} foot={d ? `${online.toLocaleString()} online now` : undefined} />
          <Stat label="Device messages" value={m.value} unit={m.unit} foot="Into Floor over MQTT" />
          <Stat label="Database" value={db.value} unit={db.unit} foot={d ? `In ${projects} project databases` : undefined} />
          <Stat label="Files" value={f.value} unit={f.unit} foot="Files and recordings" />
        </Stats>
        <Stats label="Traffic">
          <Stat label="Data out" value={o.value} unit={o.unit} foot="Sites, apps, files, streams" />
          <Stat label="Calls into Floor" value={c.value} unit={c.unit} foot="API and realtime" />
          <Stat label="AI tokens" value={ai.value} unit={ai.unit} foot="Ask Floor and teams' AI calls" />
          <Stat label="People" value={d ? d.people.total : '…'} foot={d ? `${d.people.active_7d} active this week` : undefined} />
        </Stats>
        <Card aria-label="By team" className="gap-0 overflow-hidden p-0">
          <div className="flex flex-col border-b border-divider px-4 py-2.5">
            <h2 className="m-0 text-[14px] font-medium text-heading">By team</h2>
            <span className="text-[12.5px] text-muted-foreground">What each team keeps on Floor now.</span>
          </div>
          <div className="flex flex-wrap items-center gap-2.5 border-b border-divider px-4 py-2.5">
            <span className="relative min-w-0 flex-[1_1_220px] sm:max-w-[300px]">
              <SearchIcon aria-hidden="true" className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" />
              <Input
                aria-label="Search teams"
                type="search"
                placeholder="Search teams"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                className="h-8 pl-9"
              />
            </span>
            <Select
              aria-label="Sort"
              value={sort}
              onValueChange={(v) => setSort(v as Sort)}
              className="ml-auto min-w-44"
              options={[
                { value: 'devices', label: 'Most devices first' },
                { value: 'database', label: 'Biggest database first' },
                { value: 'files', label: 'Most files first' },
                { value: 'name', label: 'By name' },
              ]}
            />
          </div>
          {summary.error ? (
            <p className="m-0 px-4 py-4 text-destructive">{errorMessage(summary.error)}</p>
          ) : !d ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">Loading…</p>
          ) : rows.length === 0 ? (
            <p className="m-0 px-4 py-4 text-muted-foreground">No teams match.</p>
          ) : (
            <Table stackBelow={640}>
              <TableHeader>
                <TableRow>
                  <TableHead>Team</TableHead>
                  <TableHead className="text-right">Devices</TableHead>
                  <TableHead className="text-right">Online</TableHead>
                  <TableHead className="text-right">Database</TableHead>
                  <TableHead className="text-right">Files</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {rows.map((t) => (
                  <TableRow key={t.slug} className="cursor-pointer" onClick={() => navigate(paths.adminTeam(t.slug))}>
                    <TableCell>
                      <span className="flex min-w-0 items-center gap-3">
                        <TeamTile name={t.name} />
                        <span className="flex min-w-0 flex-col">
                          <Link
                            to={paths.adminTeam(t.slug)}
                            className="truncate text-heading no-underline hover:underline"
                            onClick={(e) => e.stopPropagation()}
                          >
                            {t.name}
                          </Link>
                          <span className="text-[12.5px] text-muted-foreground">
                            {t.projects.length} {t.projects.length === 1 ? 'project' : 'projects'}
                          </span>
                        </span>
                      </span>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{t.devices.toLocaleString()}</TableCell>
                    <TableCell className="text-right tabular-nums">{t.devices_online.toLocaleString()}</TableCell>
                    <TableCell className="text-right whitespace-nowrap tabular-nums">{formatBytes(t.database_bytes)}</TableCell>
                    <TableCell className="text-right whitespace-nowrap tabular-nums">{formatBytes(t.file_bytes)}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </Card>
      </PageWithRail>
    </>
  )
}
