import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useQueryClient } from '@tanstack/react-query'
import { ArrowLeftIcon, RotateCwIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link, useParams } from 'react-router'

import { DeviceStatusBadge } from '@/components/devices/shared'
import { DetailState } from '@/components/layout/DetailState'
import { Button } from '@/components/ui/button'
import { api, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useDevice } from '@/lib/queries'
import { formatDuration } from '@/lib/utils'

type State = { at: 'ringing' } | { at: 'connected'; since: number } | { at: 'ended'; reason: string }

/** The terminal stays dark in both themes, like every terminal. */
const THEME = {
  background: '#0b0d10',
  foreground: '#d9dee5',
  cursor: '#4cc38a',
  cursorAccent: '#0b0d10',
  selectionBackground: '#2b6a3f80',
  black: '#1c2026',
  brightBlack: '#5b6470',
  red: '#f2555a',
  brightRed: '#ff7b80',
  green: '#4cc38a',
  brightGreen: '#6fdca6',
  yellow: '#f0b93b',
  brightYellow: '#ffd36b',
  blue: '#5b9cf5',
  brightBlue: '#86b8ff',
  magenta: '#b07cf2',
  brightMagenta: '#cba3ff',
  cyan: '#4cc3c3',
  brightCyan: '#7fe0e0',
  white: '#d9dee5',
  brightWhite: '#f2f4f7',
}

function wsUrl(path: string) {
  const { protocol, host } = window.location
  return `${protocol === 'https:' ? 'wss' : 'ws'}://${host}${path}`
}

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [])
  return <>{formatDuration(Math.max(0, Math.round((now - since) / 1000)))}</>
}

/** A shell on one Linux device, through Floor Connect. The device dials out; nothing listens on it. */
export function DeviceConnect() {
  const { slug = '', id = '' } = useParams()
  const device = useDevice(slug, id)
  const d = device.data
  const host = useRef<HTMLDivElement>(null)
  const socket = useRef<WebSocket | null>(null)
  const leaving = useRef(false)
  const [state, setState] = useState<State>({ at: 'ringing' })
  const [attempt, setAttempt] = useState(0)
  const qc = useQueryClient()
  useDocumentTitle(d ? `${d.hardware_id} terminal` : 'Terminal')
  usePaneCrumb(d ? `${d.hardware_id} · Terminal` : undefined)

  const hw = d?.status === 'active' && d.online ? d.hardware_id : null
  useEffect(() => {
    if (!hw || !host.current) return
    const term = new Terminal({
      theme: THEME,
      fontFamily: '"Geist Mono Variable", "Geist Mono", ui-monospace, monospace',
      fontSize: 13.5,
      lineHeight: 1.25,
      cursorBlink: true,
      scrollback: 5000,
      allowProposedApi: false,
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(host.current)
    fit.fit()
    const live = { closed: false }
    let ended = false
    const finish = (reason: string) => {
      if (ended) return
      ended = true
      term.options.disableStdin = true
      term.options.cursorBlink = false
      setState({ at: 'ended', reason })
      term.write(`\r\n\x1b[2m${reason}\x1b[0m\r\n`)
      void qc.invalidateQueries({ queryKey: ['connect-sessions', slug] })
    }
    term.write('\x1b[2mRinging ' + hw + '…\x1b[0m\r\n')
    api
      .startConnect(slug, hw, { cols: term.cols, rows: term.rows })
      .then((started) => {
        if (live.closed) return
        const ws = new WebSocket(wsUrl(started.path))
        ws.binaryType = 'arraybuffer'
        socket.current = ws
        ws.onmessage = (ev) => {
          if (typeof ev.data !== 'string') {
            term.write(new Uint8Array(ev.data as ArrayBuffer))
            return
          }
          const msg = JSON.parse(ev.data) as { type: string; state?: string; message?: string; code?: number }
          if (msg.type === 'status' && msg.state === 'connected') {
            term.reset()
            setState({ at: 'connected', since: Date.now() })
            ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
            term.focus()
          } else if (msg.type === 'error') finish(`Couldn't connect: ${msg.message}.`)
          else if (msg.type === 'exit') finish('The shell exited.')
        }
        ws.onclose = (ev) => finish(leaving.current ? 'You ended the session.' : ev.reason ? `Session ended: ${ev.reason}.` : 'Session ended.')
        term.onData((data) => ws.readyState === WebSocket.OPEN && ws.send(new TextEncoder().encode(data)))
        term.onResize(({ cols, rows }) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify({ type: 'resize', cols, rows })))
      })
      .catch((e) => finish(`Couldn't connect: ${errorMessage(e)}`))
    const ro = new ResizeObserver(() => fit.fit())
    ro.observe(host.current)
    return () => {
      live.closed = true
      ro.disconnect()
      socket.current?.close(1000, 'the terminal was closed')
      socket.current = null
      term.dispose()
    }
  }, [hw, slug, attempt, qc])

  if (!d) return <DetailState error={device.error} what="device" back={{ to: paths.devices(slug), label: 'Back to devices' }} />
  const back = paths.device(slug, d.id)
  const offline = d.status !== 'active' || !d.online

  return (
    <div className="flex h-[calc(100dvh-168px)] min-h-[420px] flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <Button variant="ghost" size="icon" asChild aria-label="Back to the device">
            <Link to={back}>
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
        <div className="flex items-center gap-2">
          {state.at === 'ended' && !offline ? (
            <Button
              variant="secondary"
              onClick={() => {
                leaving.current = false
                setState({ at: 'ringing' })
                setAttempt((n) => n + 1)
              }}
            >
              <RotateCwIcon />
              Connect again
            </Button>
          ) : null}
          {state.at !== 'ended' && !offline ? (
            <Button
              variant="danger-outline"
              onClick={() => {
                leaving.current = true
                socket.current?.close(1000, 'the terminal was closed')
              }}
            >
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
          <div ref={host} className="h-full w-full" data-agent-hidden />
        )}
      </div>
      <p className="m-0 text-[13px] text-muted-foreground">
        You type as the user the device’s agent runs as. Floor records who connected, when, for how long and how much went each way, not what you typed.{' '}
        <span className="font-mono text-[12.5px] whitespace-nowrap">
          floor connect {slug}/{d.hardware_id}
        </span>{' '}
        does the same from your terminal.
      </p>
    </div>
  )
}
