import { useEffect, useRef, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Switch } from '@/components/ui/switch'
import { api, type Camera, errorMessage, type ViewerLease } from '@/lib/api'
import { useMe, useUpdateCamera } from '@/lib/queries'
import { cameraStatus } from '@/components/media/shared'

type PlayState = 'leasing' | 'waiting' | 'connecting' | 'playing' | 'error'

/** Play a WHEP stream: offer, POST it with the viewer token, apply the answer. */
async function whep(url: string, token: string, video: HTMLVideoElement, signal: AbortSignal) {
  const pc = new RTCPeerConnection()
  signal.addEventListener('abort', () => pc.close())
  pc.addTransceiver('video', { direction: 'recvonly' })
  pc.addTransceiver('audio', { direction: 'recvonly' })
  pc.ontrack = (e) => {
    if (e.streams[0] && video.srcObject !== e.streams[0]) video.srcObject = e.streams[0]
  }
  await pc.setLocalDescription(await pc.createOffer())
  // Send the offer with its candidates gathered (no trickle), giving up waiting after 2 s.
  await new Promise<void>((resolve) => {
    if (pc.iceGatheringState === 'complete') return resolve()
    const done = () => pc.iceGatheringState === 'complete' && resolve()
    pc.addEventListener('icegatheringstatechange', done)
    setTimeout(resolve, 2000)
  })
  const res = await fetch(url, {
    method: 'POST',
    headers: { 'content-type': 'application/sdp', authorization: `Bearer ${token}` },
    body: pc.localDescription?.sdp,
    signal,
  })
  if (!res.ok) {
    pc.close()
    return { ok: false as const, status: res.status }
  }
  await pc.setRemoteDescription({ type: 'answer', sdp: await res.text() })
  return { ok: true as const, pc }
}

/**
 * Watch one camera: holds a viewer lease (so an on-demand camera starts pushing), renews it,
 * and ends it on close.
 */
export function CameraViewer({ camera, onClose }: { camera: Camera | null; onClose: () => void }) {
  return (
    <Dialog open={!!camera} onOpenChange={(o) => !o && onClose()}>
      {camera ? <ViewerBody key={camera.id} camera={camera} onClose={onClose} /> : null}
    </Dialog>
  )
}

function ViewerBody({ camera, onClose }: { camera: Camera; onClose: () => void }) {
  const me = useMe()
  const update = useUpdateCamera()
  const video = useRef<HTMLVideoElement>(null)
  const [state, setState] = useState<PlayState>('leasing')
  const [error, setError] = useState<string | null>(null)
  const viewer = me.data?.kind === 'user' ? `${me.data.user.name} (console)` : 'Console'
  const ready = !me.isPending

  useEffect(() => {
    if (!ready) return
    const abort = new AbortController()
    // Mutable state of this connection attempt, shared by its callbacks.
    const held: {
      lease: ViewerLease | null
      renew?: ReturnType<typeof setInterval>
      retry?: ReturnType<typeof setTimeout>
    } = { lease: null }

    async function connect() {
      const lease = held.lease
      if (abort.signal.aborted || !lease || !video.current) return
      const cam = lease.cameras[0]
      if (!cam) return
      setState('connecting')
      try {
        const r = await whep(cam.whep_url, lease.token, video.current, abort.signal)
        if (r.ok) {
          setState('playing')
          r.pc.addEventListener('connectionstatechange', () => {
            if (['failed', 'disconnected'].includes(r.pc.connectionState) && !abort.signal.aborted) {
              r.pc.close()
              setState('waiting')
              held.retry = setTimeout(connect, 2000)
            }
          })
        } else {
          // 404 until the camera publishes; keep trying while the dialog is open.
          setState(r.status === 404 ? 'waiting' : 'error')
          if (r.status !== 404) setError(`MediaMTX answered ${r.status}`)
          held.retry = setTimeout(connect, 2000)
        }
      } catch (e) {
        if (abort.signal.aborted) return
        setState('error')
        setError(errorMessage(e))
        held.retry = setTimeout(connect, 3000)
      }
    }

    api
      .createLease(camera.project, { cameras: [camera.name], viewer })
      .then((l) => {
        if (abort.signal.aborted) {
          void api.endLease(camera.project, l.id).catch(() => {})
          return
        }
        held.lease = l
        held.renew = setInterval(
          () => {
            if (!held.lease) return
            api
              .renewLease(camera.project, held.lease.id)
              .then((n) => {
                held.lease = n
              })
              .catch((e) => setError(errorMessage(e)))
          },
          Math.max(5, l.renew_every_secs) * 1000,
        )
        void connect()
      })
      .catch((e) => {
        setState('error')
        setError(errorMessage(e))
      })

    return () => {
      abort.abort()
      clearInterval(held.renew)
      clearTimeout(held.retry)
      if (held.lease) void api.endLease(camera.project, held.lease.id).catch(() => {})
    }
  }, [camera.id, camera.name, camera.project, ready, viewer])

  const status = cameraStatus[camera.status]
  const message = {
    leasing: 'Asking the camera to push…',
    waiting: camera.on_demand
      ? 'Waiting for the camera to start pushing. On-demand cameras take a few seconds.'
      : 'Waiting for the stream…',
    connecting: 'Connecting…',
    playing: '',
    error: error ?? 'Could not play the stream.',
  }[state]

  return (
    <DialogContent className="max-w-4xl">
      <DialogHeader>
        <DialogTitle className="flex flex-wrap items-center gap-2.5">
          {camera.label || camera.name}
          <Badge tone={status.tone}>{status.label}</Badge>
        </DialogTitle>
        <DialogDescription>
          <span className="font-mono">{camera.path}</span>
          {camera.tracks.length ? ` · ${camera.tracks.join(', ')}` : ''}
          {camera.bitrate_kbps ? ` · ${camera.bitrate_kbps} kbps` : ''}
        </DialogDescription>
      </DialogHeader>
      <div className="relative aspect-video overflow-hidden rounded-lg bg-[#1B2430]">
        <video ref={video} autoPlay muted playsInline controls className="size-full object-contain">
          <track kind="captions" />
        </video>
        {state !== 'playing' ? (
          <div
            role="status"
            className={`absolute inset-0 flex items-center justify-center px-6 text-center text-[13px] ${state === 'error' ? 'text-[#FCA5A5]' : 'text-[#CBD5DC]'}`}
          >
            {message}
          </div>
        ) : null}
      </div>
      <div className="flex flex-wrap gap-x-8 gap-y-3 text-[13px]">
        <label className="flex items-center gap-3">
          <Switch
            checked={camera.on_demand}
            disabled={update.isPending}
            onCheckedChange={(on_demand) =>
              update.mutate({ slug: camera.project, name: camera.name, body: { on_demand } })
            }
          />
          <span>
            <span className="font-semibold text-heading">Push only while watched</span>
            <span className="block text-muted-foreground">Saves the site's uplink.</span>
          </span>
        </label>
        <label className="flex items-center gap-3">
          <Switch
            checked={camera.record}
            disabled={update.isPending}
            onCheckedChange={(record) =>
              update.mutate({ slug: camera.project, name: camera.name, body: { record } })
            }
          />
          <span>
            <span className="font-semibold text-heading">Record</span>
            <span className="block text-muted-foreground">
              Keeps {camera.record_days} days in storage; the camera then pushes all the time.
            </span>
          </span>
        </label>
      </div>
      {update.error ? (
        <p className="m-0 text-[13px] text-destructive" role="alert">
          {errorMessage(update.error)}
        </p>
      ) : null}
      <DialogFooter>
        <Button variant="secondary" onClick={onClose}>
          Close
        </Button>
      </DialogFooter>
    </DialogContent>
  )
}
