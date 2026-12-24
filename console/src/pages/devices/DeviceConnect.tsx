import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { useParams } from 'react-router'

import { ConnectFrame, type ConnectMessage, type ConnectState, wsUrl } from '@/components/devices/ConnectFrame'
import { DetailState } from '@/components/layout/DetailState'
import { api, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useDevice } from '@/lib/queries'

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

/** A shell on one Linux device, through Floor Connect. The device dials out; nothing listens on it. */
export function DeviceConnect() {
  const { slug = '', id = '' } = useParams()
  const device = useDevice(slug, id)
  const d = device.data
  const host = useRef<HTMLDivElement>(null)
  const socket = useRef<WebSocket | null>(null)
  const leaving = useRef(false)
  const [state, setState] = useState<ConnectState>({ at: 'ringing' })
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
          const msg = JSON.parse(ev.data) as ConnectMessage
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

  return (
    <ConnectFrame
      device={d}
      shows="terminal"
      state={state}
      onAgain={() => {
        leaving.current = false
        setState({ at: 'ringing' })
        setAttempt((n) => n + 1)
      }}
      onEnd={() => {
        leaving.current = true
        socket.current?.close(1000, 'the terminal was closed')
      }}
      note={
        <>
          You type as the user the device’s agent runs as. Floor records who connected, when, for how long and how much went each way, not what you typed.{' '}
          <span className="font-mono text-[12.5px] whitespace-nowrap">
            floor connect {slug}/{d.hardware_id}
          </span>{' '}
          does the same from your terminal.
        </>
      }
    >
      <div ref={host} className="h-full w-full" data-agent-hidden />
    </ConnectFrame>
  )
}
