import { useState } from 'react'
import type * as React from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { type Device, type DeviceCommand, type DeviceConfig, errorMessage } from '@/lib/api'
import { useDeviceCommands, useDeviceConfig, usePatchDeviceConfig, useSendCommand } from '@/lib/queries'
import { formatTime, formatWhen } from '@/lib/utils'

const show = (v: unknown) => (v === undefined || v === null ? '—' : typeof v === 'string' ? v : JSON.stringify(v))

function EditConfigDialog({
  device,
  config,
  open,
  onOpenChange,
}: {
  device: Device
  config: DeviceConfig
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const patch = usePatchDeviceConfig(device.project, device.hardware_id)
  const [text, setText] = useState<string | null>(null)
  const value = text ?? JSON.stringify(config.desired, null, 2)
  let parsed: Record<string, unknown> | null = null
  let problem: string | null = null
  try {
    const v: unknown = JSON.parse(value)
    if (v && typeof v === 'object' && !Array.isArray(v)) parsed = v as Record<string, unknown>
    else problem = 'The config is one JSON object: {"setting": value, …}'
  } catch {
    problem = 'Not valid JSON.'
  }

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setText(null)
      patch.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!parsed) return
    const remove = Object.keys(config.desired).filter((k) => !(k in parsed))
    const ok = await patch.mutateAsync({ set: parsed, remove }).catch(() => null)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>Desired config of {device.hardware_id}</DialogTitle>
          <DialogDescription>
            Saved and published retained on{' '}
            <span className="font-mono">
              {device.project}/{device.hardware_id}/config
            </span>{' '}
            as version {config.version + 1}. The device gets it now, or whenever it next connects.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Settings (JSON)" htmlFor="cfg-json" error={problem}>
            <Textarea
              id="cfg-json"
              value={value}
              onChange={(e) => setText(e.target.value)}
              rows={10}
              className="font-mono text-[13px]"
              spellCheck={false}
            />
          </Field>
          {patch.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(patch.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!parsed || patch.isPending}>
              {patch.isPending ? 'Publishing…' : 'Save and publish'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function ConfigCard({ device }: { device: Device }) {
  const config = useDeviceConfig(device.project, device.hardware_id)
  const [editing, setEditing] = useState(false)
  const c = config.data
  return (
    <Card aria-labelledby="dd-config">
      <CardHeader className="flex-wrap">
        <CardTitle id="dd-config">Configuration</CardTitle>
        <div className="flex items-center gap-2">
          {c?.pending_since ? (
            <Badge tone="warning">Change pending since {formatTime(c.pending_since)}</Badge>
          ) : c && c.settings.length ? (
            <Badge tone="success">In sync</Badge>
          ) : null}
          {c ? (
            <Button size="sm" variant="secondary" onClick={() => setEditing(true)}>
              Edit
            </Button>
          ) : null}
        </div>
      </CardHeader>
      <CardContent className="flex flex-col gap-2.5">
        {config.error ? (
          <p className="m-0 text-destructive">{errorMessage(config.error)}</p>
        ) : !c ? (
          <p className="m-0 text-muted-foreground">Loading…</p>
        ) : c.settings.length === 0 ? (
          <p className="m-0 text-[13px] text-subtle">
            No settings yet. Edit to send the device its first config.
          </p>
        ) : (
          <table className="w-full border-collapse text-[13px]">
            <thead>
              <tr className="text-left text-subtle">
                <th scope="col" className="py-1.5 font-semibold">
                  Setting
                </th>
                <th scope="col" className="px-2 py-1.5 font-semibold">
                  Desired
                </th>
                <th scope="col" className="px-2 py-1.5 font-semibold">
                  Reported
                </th>
                <th scope="col" className="py-1.5">
                  <span className="sr-only">State</span>
                </th>
              </tr>
            </thead>
            <tbody className="font-mono">
              {c.settings.map((s) => (
                <tr key={s.key} className={`border-t border-divider ${s.in_sync ? '' : 'bg-[#FFFCF5]'}`}>
                  <td className="py-2">{s.key}</td>
                  <td className="max-w-40 truncate px-2 py-2">{show(s.desired)}</td>
                  <td className="max-w-40 truncate px-2 py-2">{show(s.reported)}</td>
                  <td className={`py-2 font-sans font-semibold ${s.in_sync ? 'text-success' : 'text-warning'}`}>
                    {s.desired === undefined || s.desired === null ? 'Reported only' : s.in_sync ? 'In sync' : 'Pending'}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="m-0 text-[13px] text-muted-foreground">
          Desired config is published retained on{' '}
          <span className="font-mono">
            {device.project}/{device.hardware_id}/config
          </span>
          ; the device reports back on <span className="font-mono">state</span>
          {c?.reported_at ? ` (last ${formatWhen(c.reported_at)})` : ''}.
        </p>
      </CardContent>
      {c ? <EditConfigDialog device={device} config={c} open={editing} onOpenChange={setEditing} /> : null}
    </Card>
  )
}

function took(c: DeviceCommand) {
  if (!c.answered_at) return ''
  const secs = (new Date(c.answered_at).getTime() - new Date(c.sent_at).getTime()) / 1000
  return secs < 1 ? `${Math.round(secs * 1000)} ms` : `${secs.toFixed(1)} s`
}

function CommandStatusBadge({ c }: { c: DeviceCommand }) {
  switch (c.status) {
    case 'sent':
      return <Badge tone="brand">Sent · waiting for ack</Badge>
    case 'acked':
      return <Badge tone="success">Acked in {took(c)}</Badge>
    case 'failed':
      return <Badge tone="danger">Failed</Badge>
    default:
      return <Badge tone="danger">Timed out after {c.timeout_secs} s</Badge>
  }
}

export function CommandsCard({ device }: { device: Device }) {
  const commands = useDeviceCommands(device.project, device.hardware_id)
  const list = commands.data ?? []
  return (
    <Card aria-labelledby="dd-cmds">
      <CardHeader>
        <CardTitle id="dd-cmds">Commands</CardTitle>
      </CardHeader>
      <CardContent>
        {commands.error ? (
          <p className="m-0 text-destructive">{errorMessage(commands.error)}</p>
        ) : list.length === 0 ? (
          <p className="m-0 text-[13px] text-subtle">
            No commands yet. Commands go out on{' '}
            <span className="font-mono">
              {device.project}/{device.hardware_id}/cmd
            </span>{' '}
            and the device answers on <span className="font-mono">cmd/ack</span>.
          </p>
        ) : (
          <table className="w-full border-collapse text-[13px]">
            <thead>
              <tr className="text-left text-subtle">
                <th scope="col" className="py-1.5 font-semibold">
                  Command
                </th>
                <th scope="col" className="px-2 py-1.5 font-semibold">
                  Sent
                </th>
                <th scope="col" className="py-1.5 font-semibold">
                  Status
                </th>
              </tr>
            </thead>
            <tbody>
              {list.slice(0, 10).map((c) => (
                <tr key={c.id} className="border-t border-divider align-top">
                  <td className="py-2">
                    <div className="font-mono text-heading">
                      {c.name}
                      {c.args && typeof c.args === 'object' && Object.keys(c.args).length ? (
                        <span className="text-subtle"> {JSON.stringify(c.args)}</span>
                      ) : null}
                    </div>
                    <div className="text-muted-foreground">by {c.sent_by}</div>
                  </td>
                  <td className="px-2 py-2 text-subtle">{formatWhen(c.sent_at)}</td>
                  <td className="py-2">
                    <CommandStatusBadge c={c} />
                    {c.error ? <div className="mt-0.5 text-destructive">{c.error}</div> : null}
                    {c.status === 'acked' && c.result !== null && c.result !== undefined ? (
                      <div className="mt-0.5 max-w-56 truncate font-mono text-[12px] text-subtle">
                        {show(c.result)}
                      </div>
                    ) : null}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  )
}

export function SendCommandDialog({
  device,
  open,
  onOpenChange,
}: {
  device: Device
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const send = useSendCommand(device.project, device.hardware_id)
  const [name, setName] = useState('')
  const [args, setArgs] = useState('{}')
  const [timeout, setTimeoutSecs] = useState('30')
  let argsProblem: string | null = null
  try {
    JSON.parse(args)
  } catch {
    argsProblem = 'Must be JSON.'
  }
  const nameOk = /^[a-z0-9][a-z0-9._-]{0,63}$/.test(name)
  const t = Number(timeout)
  const timeoutProblem = Number.isInteger(t) && t >= 1 && t <= 3600 ? null : '1-3600 seconds.'

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setArgs('{}')
      setTimeoutSecs('30')
      send.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!nameOk || argsProblem || timeoutProblem) return
    const ok = await send
      .mutateAsync({ name, args: JSON.parse(args), timeout_secs: t })
      .catch(() => null)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Send a command to {device.hardware_id}</DialogTitle>
          <DialogDescription>
            The device must be online. Its answer shows in Commands below.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[1fr_140px] gap-3.5">
            <Field
              label="Command"
              htmlFor="cmd-name"
              error={name && !nameOk ? 'Lowercase letters, digits, . _ -' : null}
            >
              <Input
                id="cmd-name"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="relay.set"
                className="font-mono"
                autoFocus
              />
            </Field>
            <Field label="Timeout (s)" htmlFor="cmd-timeout" error={timeoutProblem}>
              <Input
                id="cmd-timeout"
                inputMode="numeric"
                value={timeout}
                onChange={(e) => setTimeoutSecs(e.target.value.replace(/\D/g, ''))}
              />
            </Field>
          </div>
          <Field label="Arguments (JSON)" htmlFor="cmd-args" error={argsProblem}>
            <Textarea
              id="cmd-args"
              value={args}
              onChange={(e) => setArgs(e.target.value)}
              rows={4}
              className="font-mono text-[13px]"
              spellCheck={false}
            />
          </Field>
          {send.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(send.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!nameOk || !!argsProblem || !!timeoutProblem || send.isPending}>
              {send.isPending ? 'Sending…' : 'Send command'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
