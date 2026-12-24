import { useQuery } from '@tanstack/react-query'
import { ArrowLeftIcon, RotateCwIcon } from 'lucide-react'
import { useEffect, useState } from 'react'
import type * as React from 'react'
import { Link, useNavigate } from 'react-router'

import { DeviceStatusBadge } from '@/components/devices/shared'
import { Button } from '@/components/ui/button'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import { api, type Device } from '@/lib/api'
import { paths } from '@/lib/paths'
import { formatDuration } from '@/lib/utils'

/** How a session on a device is going. */
export type ConnectState = { at: 'ringing' } | { at: 'connected'; since: number } | { at: 'ended'; reason: string }

/** What Floor says on a session's WebSocket, beside the device's bytes. */
export interface ConnectMessage {
  type: string
  state?: string
  message?: string
  code?: number
}

export function wsUrl(path: string) {
  const { protocol, host } = window.location
  return `${protocol === 'https:' ? 'wss' : 'ws'}://${host}${path}`
}

/** What Floor Connect can do on a device now. */
export function useConnectInfo(device?: Device) {
  return useQuery({
    queryKey: ['connect-info', device?.project, device?.hardware_id, device?.online],
    queryFn: () => api.connectInfo(device!.project, device!.hardware_id),
    enabled: !!device,
  })
}

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  return <>{formatDuration(Math.max(0, Math.round((now - since) / 1000)))}</>
}

/** The page around a device's terminal or its screen: which device, how it's going, and the way out. */
export function ConnectFrame({
  device: d,
  shows,
  state,
  onAgain,
  onEnd,
  actions,
  children,
  note,
}: {
  device: Device
  shows: 'terminal' | 'screen'
  state: ConnectState
  onAgain: () => void
  onEnd: () => void
  /** Buttons for while it's connected. */
  actions?: React.ReactNode
  children: React.ReactNode
  note: React.ReactNode
}) {
  const navigate = useNavigate()
  const info = useConnectInfo(d)
  const offline = d.status !== 'active' || !d.online

  return (
    <div className="flex h-[calc(100dvh-168px)] min-h-[420px] flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <Button variant="ghost" size="icon" asChild aria-label="Back to the device">
            <Link to={paths.device(d.project, d.id)}>
              <ArrowLeftIcon />
            </Link>
          </Button>
          <h1 className="m-0 truncate text-[20px] font-semibold tracking-[-0.02em]">{d.hardware_id}</h1>
          <DeviceStatusBadge device={d} />
          <span className="text-[13.5px] text-muted-foreground">
            {offline ? (
              'Offline, so it can’t answer'
            ) : state.at === 'ringing' ? (
              'Ringing…'
            ) : state.at === 'connected' ? (
              <>
                Connected · <Elapsed since={state.since} />
              </>
            ) : (
              'Ended'
            )}
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {info.data?.screen || shows === 'screen' ? (
            <ToggleGroup
              type="single"
              variant="segment"
              size="sm"
              aria-label="What to open"
              value={shows}
              onValueChange={(v) => {
                if (v && v !== shows) navigate(v === 'screen' ? paths.deviceScreen(d.project, d.id) : paths.deviceConnect(d.project, d.id), { replace: true })
              }}
            >
              <ToggleGroupItem value="terminal">Terminal</ToggleGroupItem>
              <ToggleGroupItem value="screen">Screen</ToggleGroupItem>
            </ToggleGroup>
          ) : null}
          {state.at === 'connected' && !offline ? actions : null}
          {state.at === 'ended' && !offline ? (
            <Button variant="secondary" onClick={onAgain}>
              <RotateCwIcon />
              Connect again
            </Button>
          ) : null}
          {state.at !== 'ended' && !offline ? (
            <Button variant="danger-outline" onClick={onEnd}>
              End session
            </Button>
          ) : null}
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-hidden rounded-xl border border-[#1f242b] bg-[#0b0d10] p-3 shadow-sm">
        {offline ? (
          <div className="flex h-full items-center justify-center font-mono text-[13.5px] text-[#8b95a3]">
            {d.hardware_id} isn’t connected to Floor right now. It rings when it’s back online.
          </div>
        ) : (
          children
        )}
      </div>
      <p className="m-0 text-[13px] text-muted-foreground">{note}</p>
    </div>
  )
}
