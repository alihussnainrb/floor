import RFB from '@novnc/novnc'
import { useQueryClient } from '@tanstack/react-query'
import { CameraIcon, MaximizeIcon, MousePointer2Icon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { useParams } from 'react-router'

import { ConnectFrame, type ConnectMessage, type ConnectState, wsUrl } from '@/components/devices/ConnectFrame'
import { DetailState } from '@/components/layout/DetailState'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { api, errorMessage } from '@/lib/api'
import { usePaneCrumb } from '@/lib/crumb'
import { useDocumentTitle } from '@/lib/media'
import { paths } from '@/lib/paths'
import { useDevice } from '@/lib/queries'

/** The device's bytes without Floor's own messages between them: what noVNC takes for a socket. */
function channelOf(ws: WebSocket) {
  return {
    binaryType: 'arraybuffer',
    protocol: '',
    get readyState() {
      return ws.readyState
    },
    onopen: null as (() => void) | null,
    onmessage: null as ((e: { data: ArrayBuffer }) => void) | null,
    onclose: null as ((e: CloseEvent) => void) | null,
    onerror: null as ((e: Event) => void) | null,
    // A copy: noVNC writes its next message over the one it gave.
    send: (data: Uint8Array) => ws.send(data.slice()),
    close: () => ws.close(1000, 'the screen was closed'),
  }
}

/** A device's screen, live, through Floor Connect: to look at, and to use once asked to. */
export function DeviceScreen() {
  const { slug = '', id = '' } = useParams()
  const device = useDevice(slug, id)
  const d = device.data
  const host = useRef<HTMLDivElement>(null)
  const viewer = useRef<RFB | null>(null)
  const socket = useRef<WebSocket | null>(null)
  const leaving = useRef(false)
  const [state, setState] = useState<ConnectState>({ at: 'ringing' })
  const [control, setControl] = useState(false)
  const [attempt, setAttempt] = useState(0)
  const qc = useQueryClient()
  useDocumentTitle(d ? `${d.hardware_id} screen` : 'Screen')
  usePaneCrumb(d ? `${d.hardware_id} · Screen` : undefined)

  const hw = d?.status === 'active' && d.online ? d.hardware_id : null
  useEffect(() => {
    if (!hw || !host.current) return
    const at = host.current
    const live = { closed: false }
    let ended = false
    const finish = (reason: string) => {
      if (ended || live.closed) return
      ended = true
      setControl(false)
      setState({ at: 'ended', reason })
      void qc.invalidateQueries({ queryKey: ['connect-sessions', slug] })
    }
    api
      .startScreen(slug, hw)
      .then((started) => {
        if (live.closed) return
        const ws = new WebSocket(wsUrl(started.path))
        ws.binaryType = 'arraybuffer'
        socket.current = ws
        const channel = channelOf(ws)
        ws.onmessage = (ev) => {
          if (typeof ev.data !== 'string') {
            channel.onmessage?.({ data: ev.data as ArrayBuffer })
            return
          }
          const msg = JSON.parse(ev.data) as ConnectMessage
          if (msg.type === 'status' && msg.state === 'connected') {
            const rfb = new RFB(at, channel as unknown as WebSocket)
            rfb.viewOnly = true
            rfb.scaleViewport = true
            rfb.background = 'transparent'
            rfb.addEventListener('connect', () => setState({ at: 'connected', since: Date.now() }))
            viewer.current = rfb
          } else if (msg.type === 'error') finish(`Couldn’t show it: ${msg.message}.`)
        }
        ws.onclose = (ev) => {
          finish(leaving.current ? 'You ended the session.' : ev.reason ? `Session ended: ${ev.reason}.` : 'Session ended.')
          channel.onclose?.(ev)
        }
      })
      .catch((e) => finish(errorMessage(e)))
    return () => {
      live.closed = true
      if (!ended) viewer.current?.disconnect()
      viewer.current = null
      socket.current?.close(1000, 'the screen was closed')
      socket.current = null
    }
  }, [hw, slug, attempt, qc])

  if (!d) return <DetailState error={device.error} what="device" back={{ to: paths.devices(slug), label: 'Back to devices' }} />

  const take = (on: boolean) => {
    if (!viewer.current) return
    viewer.current.viewOnly = !on
    if (on) viewer.current.focus()
    setControl(on)
  }
  const save = () =>
    viewer.current?.toBlob((picture) => {
      if (!picture) return
      const link = document.createElement('a')
      link.href = URL.createObjectURL(picture)
      const now = new Date().toISOString().slice(0, 19).replace(/[-:]/g, '').replace('T', '-')
      link.download = `${d.hardware_id}-${now}.png`
      link.click()
      setTimeout(() => URL.revokeObjectURL(link.href), 10_000)
    }, 'image/png')

  return (
    <ConnectFrame
      device={d}
      shows="screen"
      state={state}
      onAgain={() => {
        leaving.current = false
        setState({ at: 'ringing' })
        setAttempt((n) => n + 1)
      }}
      onEnd={() => {
        leaving.current = true
        socket.current?.close(1000, 'the screen was closed')
      }}
      actions={
        <>
          <Button variant="ghost" size="icon" aria-label="Save a picture of it" title="Save a picture of it" onClick={save}>
            <CameraIcon />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            aria-label="Full screen"
            title="Full screen"
            onClick={() => void host.current?.requestFullscreen().catch(() => toast.error('This browser doesn’t show it full screen'))}
          >
            <MaximizeIcon />
          </Button>
          <Button variant={control ? 'secondary' : 'primary'} onClick={() => take(!control)}>
            <MousePointer2Icon />
            {control ? 'Stop control' : 'Take control'}
          </Button>
        </>
      }
      note={
        control ? (
          <>Your mouse and keyboard work on the device now, also for whoever sits at it.</>
        ) : (
          <>
            You’re only looking. Nothing on the device tells the person at it that you are. Floor records who looked, when and for how long, not what was on it.{' '}
            <span className="font-mono text-[12.5px] whitespace-nowrap">
              floor connect {slug}/{d.hardware_id} --screenshot
            </span>{' '}
            saves a picture of it from your terminal.
          </>
        )
      }
    >
      <div className="relative h-full w-full">
        {/* The device's own pointer is in the picture; the browser's shows where a click goes. */}
        <div ref={host} className="h-full w-full [&_canvas]:cursor-default!" data-agent-hidden />
        {state.at !== 'connected' ? (
          <p role="status" className="absolute inset-0 m-0 flex items-center justify-center px-6 text-center text-[14px] text-[#8b95a3]">
            {state.at === 'ended' ? state.reason : `Ringing ${d.hardware_id}…`}
          </p>
        ) : null}
      </div>
    </ConnectFrame>
  )
}
