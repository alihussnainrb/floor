import { useState } from 'react'
import type * as React from 'react'

import { LoadError } from '@/components/layout/LoadError'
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
import { SkeletonRows } from '@/components/ui/skeleton'
import { type Device, type DeviceCommand, type DeviceConfig, errorMessage } from '@/lib/api'
import { useDeviceCommands, useDeviceConfig, usePatchDeviceConfig, useSendCommand } from '@/lib/queries'
import { cn, formatWhen, whenIn } from '@/lib/utils'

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
            <p className="m-0 text-[14px] text-destructive" role="alert">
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

/** What Floor asked it to run with, beside what it says it runs with. */
export function ConfigCard({ device }: { device: Device }) {
  const config = useDeviceConfig(device.project, device.hardware_id)
  const [editing, setEditing] = useState(false)
  const c = config.data
  const waiting = c?.settings.filter((s) => !s.in_sync && s.desired !== undefined && s.desired !== null).length ?? 0
  return (
    <Card aria-labelledby="dd-config" className="overflow-hidden">
      <CardHeader>
        <span className="min-w-0">
          <CardTitle id="dd-config">Configuration</CardTitle>
          {c?.settings.length ? (
            <span className={cn('block truncate text-[13px]', waiting ? 'text-warning' : 'text-muted-foreground')}>
              {waiting ? `${waiting} ${waiting === 1 ? 'change' : 'changes'} waiting since ${whenIn(c.pending_since ?? new Date().toISOString())}` : 'It runs with all of these'}
            </span>
          ) : null}
        </span>
        {c ? (
          <Button size="sm" variant="secondary" onClick={() => setEditing(true)}>
            Edit
          </Button>
        ) : null}
      </CardHeader>
      {config.isLoadingError ? (
        <LoadError error={config.error} what="its configuration" />
      ) : !c ? (
        <SkeletonRows rows={3} />
      ) : c.settings.length === 0 ? (
        <CardContent className="text-[14px] text-subtle">No settings yet. Edit to send the device its first config; it gets it now, or when it next connects.</CardContent>
      ) : (
        <dl data-flush className="m-0">
          {c.settings.map((s) => {
            const only = s.desired === undefined || s.desired === null
            return (
              <div key={s.key} className="flex flex-wrap items-baseline gap-x-4 gap-y-0.5 border-divider px-4 py-2.5 [&:not(:last-child)]:border-b">
                <dt className="min-w-0 flex-[1_1_120px] font-mono text-[13px] break-all text-subtle">{s.key}</dt>
                {/* Whole values, wrapped: long schedules have to be readable and comparable. */}
                <dd className="m-0 min-w-0 flex-[1_1_120px] text-right font-mono text-[13px] break-all text-heading">
                  {show(only ? s.reported : s.desired)}
                  {only ? (
                    <span className="block font-sans text-[12px] text-faint">Set on the device</span>
                  ) : s.in_sync ? null : (
                    <span className="block font-sans text-[12px] text-warning">{s.reported === undefined || s.reported === null ? 'Not reported yet' : <>Still runs {show(s.reported)}</>}</span>
                  )}
                </dd>
              </div>
            )
          })}
        </dl>
      )}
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
      return <Badge tone="brand">Waiting for an answer</Badge>
    case 'acked':
      return <Badge tone="success">Answered in {took(c)}</Badge>
    case 'failed':
      return <Badge tone="danger">Failed</Badge>
    default:
      return <Badge tone="danger">No answer in {c.timeout_secs} s</Badge>
  }
}

export function CommandsCard({ device }: { device: Device }) {
  const commands = useDeviceCommands(device.project, device.hardware_id)
  const list = commands.data ?? []
  return (
    <Card aria-labelledby="dd-cmds" className="overflow-hidden">
      <CardHeader>
        <CardTitle id="dd-cmds">Commands</CardTitle>
      </CardHeader>
      {commands.isPending ? (
        <SkeletonRows rows={3} />
      ) : commands.isLoadingError ? (
        <LoadError error={commands.error} what="the commands" />
      ) : list.length === 0 ? (
        <CardContent className="text-[14px] text-subtle">None sent yet. Send command above runs one on the device and shows its answer here.</CardContent>
      ) : (
        <ul data-flush className="m-0 list-none p-0">
          {list.slice(0, 6).map((c) => (
            <li key={c.id} className="flex items-start justify-between gap-4 border-divider px-4 py-2.5 [&:not(:last-child)]:border-b">
              <div className="min-w-0">
                <div className="font-mono text-[13px] break-all text-heading">
                  {c.name}
                  {c.args && typeof c.args === 'object' && Object.keys(c.args).length ? <span className="text-subtle"> {JSON.stringify(c.args)}</span> : null}
                </div>
                <div className="text-[13px] text-muted-foreground">
                  {c.sent_by.split('@')[0]} · {formatWhen(c.sent_at)}
                </div>
                {c.error ? <div className="text-[13px] text-destructive">{c.error}</div> : null}
                {c.status === 'acked' && c.result !== null && c.result !== undefined ? <div className="font-mono text-[12px] break-all text-subtle">{show(c.result)}</div> : null}
              </div>
              <CommandStatusBadge c={c} />
            </li>
          ))}
        </ul>
      )}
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
            <p className="m-0 text-[14px] text-destructive" role="alert">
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
