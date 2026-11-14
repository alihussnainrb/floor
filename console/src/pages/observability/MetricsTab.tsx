import { useState } from 'react'

import { LineChart, type Series } from '@/components/charts/LineChart'
import { Card } from '@/components/ui/card'
import { Select } from '@/components/ui/select'
import { errorMessage, type PromData } from '@/lib/api'
import { useMetricInstant, useMetricRange, useSettings } from '@/lib/queries'
import { formatBytes } from '@/lib/utils'

const RANGES = [
  { value: '60', label: 'Last 1 hour' },
  { value: '360', label: 'Last 6 hours' },
  { value: '1440', label: 'Last 24 hours' },
  { value: '10080', label: 'Last 7 days' },
]

/** Real disks, not tmpfs, overlays or network mounts. */
const DISKS = 'fstype=~"ext4|xfs|btrfs"'

/** Interfaces that aren't the server's own traffic. */
const NIC = 'device!~"lo|veth.*|docker.*|br-.*|cni.*|flannel.*"'

function points(data: PromData | undefined, scale = 1): [number, number][] {
  const s = data?.result[0]?.values ?? []
  return s.map(([t, v]) => [t, Number(v) * scale])
}

function scalar(data: PromData | undefined) {
  const v = data?.result[0]?.value?.[1]
  return v === undefined ? null : Number(v)
}

function last(p: [number, number][]) {
  return p.length ? p[p.length - 1]![1] : null
}

function num(v: number | null, digits = 0) {
  return v === null || !Number.isFinite(v) ? '—' : v.toLocaleString('en-US', { maximumFractionDigits: digits })
}

function Panel({
  id,
  title,
  value,
  unit,
  children,
  error,
}: {
  id: string
  title: string
  value: React.ReactNode
  unit?: string
  children: React.ReactNode
  error?: unknown
}) {
  return (
    <Card aria-labelledby={id} className="px-[18px] py-4">
      <div className="flex items-baseline justify-between gap-3">
        <h2 id={id} className="m-0 text-sm font-bold text-heading">
          {title}
        </h2>
        <span className="text-xl font-extrabold text-heading">
          {value}
          {unit ? <span className="text-xs font-semibold text-muted-foreground"> {unit}</span> : null}
        </span>
      </div>
      {error ? <p className="m-0 mt-2 text-[13px] text-destructive">{errorMessage(error)}</p> : children}
    </Card>
  )
}

function RangePanel({
  id,
  title,
  query,
  minutes,
  unit,
  scale = 1,
  digits = 0,
  reference,
  describe,
}: {
  id: string
  title: string
  query: string
  minutes: number
  unit: string
  scale?: number
  digits?: number
  reference?: { value: number; label: string }
  describe: string
}) {
  const q = useMetricRange(query, minutes)
  const p = points(q.data, scale)
  return (
    <Panel id={id} title={title} value={num(last(p), digits)} unit={unit} error={q.error}>
      <LineChart label={describe} series={[{ label: title, points: p }]} reference={reference} loading={q.isPending} />
    </Panel>
  )
}

function MemoryPanel() {
  const total = scalar(useMetricInstant('sum(node_memory_MemTotal_bytes)').data)
  const avail = scalar(useMetricInstant('sum(node_memory_MemAvailable_bytes)').data)
  const vm = scalar(useMetricInstant('sum(process_resident_memory_bytes{job="victoriametrics"})').data)
  if (total === null || avail === null) {
    return (
      <Panel id="om-mem" title="Server memory" value="—">
        <p className="m-0 mt-3 text-[13px] text-muted-foreground">
          No node-exporter metrics yet. It runs in the compose stack (node-exporter).
        </p>
      </Panel>
    )
  }
  const used = total - avail
  const parts = [
    { label: 'Used', bytes: used, color: '#0B7C94' },
    { label: 'Free', bytes: avail, color: '#EEF2F4' },
  ]
  return (
    <Panel id="om-mem" title="Server memory" value={formatBytes(used).replace(' GB', '')} unit={`of ${formatBytes(total)}`}>
      <div className="mt-3.5 flex flex-col gap-1.5 text-[13px]">
        <div
          className="flex h-3.5 gap-0.5 overflow-hidden rounded-[7px]"
          role="img"
          aria-label={`Memory: ${formatBytes(used)} used of ${formatBytes(total)}`}
        >
          {parts.map((p) => (
            <div key={p.label} style={{ flex: p.bytes, background: p.color }} />
          ))}
        </div>
        <div className="grid grid-cols-2 gap-x-3 gap-y-1 text-subtle">
          <span>Used {formatBytes(used)}</span>
          <span>Free {formatBytes(avail)}</span>
          {vm !== null ? <span>VictoriaMetrics {formatBytes(vm)}</span> : null}
          <span>{Math.round((used / total) * 100)}% in use</span>
        </div>
      </div>
    </Panel>
  )
}

function BandwidthPanel({ minutes }: { minutes: number }) {
  const rx = useMetricRange(`sum(rate(node_network_receive_bytes_total{${NIC}}[5m])) * 8 / 1e6`, minutes)
  const tx = useMetricRange(`sum(rate(node_network_transmit_bytes_total{${NIC}}[5m])) * 8 / 1e6`, minutes)
  const inP = points(rx.data)
  const outP = points(tx.data)
  const series: Series[] = [
    { label: 'In', points: inP, area: false },
    { label: 'Out', points: outP, color: '#272D37', dashed: true },
  ]
  return (
    <Panel
      id="om-bw"
      title="Bandwidth"
      error={rx.error ?? tx.error}
      value={
        <span className="text-[13px] font-normal text-subtle">
          <span className="font-bold text-primary">in {num(last(inP), 1)}</span> ·{' '}
          <span className="font-bold text-heading">out {num(last(outP), 1)}</span> Mbps
        </span>
      }
    >
      <LineChart
        label="Inbound (solid) and outbound (dashed) network traffic in megabits per second"
        series={series}
        loading={rx.isPending || tx.isPending}
      />
    </Panel>
  )
}

export function MetricsTab() {
  const [minutes, setMinutes] = useState('360')
  const settings = useSettings()
  const m = Number(minutes)
  const cores = scalar(useMetricInstant('count(node_cpu_seconds_total{mode="idle"})').data)
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2.5">
        <p className="m-0 text-[13px] text-subtle">From VictoriaMetrics, every 15 s.</p>
        <div className="flex flex-wrap gap-2.5">
          <Select aria-label="Time range" value={minutes} onValueChange={setMinutes} options={RANGES} className="min-w-40" />
          {settings.data?.grafana_url ? (
            <a
              href={settings.data.grafana_url}
              target="_blank"
              rel="noreferrer"
              className="inline-flex min-h-10 items-center rounded-sm border border-input bg-white px-3.5 font-semibold text-heading no-underline hover:bg-muted"
            >
              Open Grafana
            </a>
          ) : null}
        </div>
      </div>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(340px,100%),1fr))] gap-4">
        <RangePanel
          id="om-req"
          title="API requests"
          unit="/min"
          minutes={m}
          query="sum(rate(floor_http_requests_total[5m])) * 60"
          describe="floord API requests per minute"
        />
        <RangePanel
          id="om-lat"
          title="API latency p99"
          unit="ms"
          minutes={m}
          query="histogram_quantile(0.99, sum by (le) (rate(floor_http_request_duration_seconds_bucket[5m]))) * 1000"
          reference={{ value: 80, label: 'alert 80 ms' }}
          describe="The API's 99th percentile latency in milliseconds, with the 80 ms alert line"
        />
        <RangePanel
          id="om-mqtt"
          title="MQTT messages"
          unit="/s"
          digits={1}
          minutes={m}
          query="sum(rate(floor_mqtt_messages_in_total[5m]))"
          describe="MQTT messages received from devices per second"
        />
        <MemoryPanel />
        <RangePanel
          id="om-cpu"
          title="Server CPU"
          unit={cores ? `% of ${cores} vCPU` : '%'}
          minutes={m}
          query={'100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))'}
          describe="Server CPU use in percent"
        />
        <BandwidthPanel minutes={m} />
        <RangePanel
          id="om-disk"
          title="Disk"
          unit="% used"
          minutes={m}
          query={`100 * max(1 - node_filesystem_avail_bytes{${DISKS}} / node_filesystem_size_bytes{${DISKS}})`}
          reference={{ value: 80, label: 'alert 80%' }}
          describe="The fullest disk's use in percent, with the 80% alert line"
        />
      </div>
    </>
  )
}
