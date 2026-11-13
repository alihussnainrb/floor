import { useState } from 'react'
import type * as React from 'react'

import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input, Textarea } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { errorMessage, type InvokeResult, type Worker, type WorkerVersion } from '@/lib/api'
import { useActivateWorkerVersion, useInvokeWorker, usePutWorker } from '@/lib/queries'
import { formatDateTime } from '@/lib/utils'

const METHODS = ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'].map((m) => ({ value: m, label: m }))

/** Send one request to the active version through the API, and show what it answered. */
export function TestRequestDialog({
  worker,
  open,
  onOpenChange,
}: {
  worker: Worker
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const invoke = useInvokeWorker()
  const [method, setMethod] = useState('GET')
  const [path, setPath] = useState('/')
  const [body, setBody] = useState('')
  const [result, setResult] = useState<InvokeResult | null>(null)

  async function send(e: React.FormEvent) {
    e.preventDefault()
    setResult(null)
    try {
      setResult(
        await invoke.mutateAsync({ slug: worker.project, name: worker.name, method, path, body }),
      )
    } catch {
      // shown from invoke.error
    }
  }

  const ok = result && result.status < 400
  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) {
          setResult(null)
          invoke.reset()
        }
      }}
    >
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>Send a test request</DialogTitle>
          <DialogDescription>
            Runs the live version of <span className="font-mono">{worker.name}</span> once. The run
            shows in its runs and logs like any other.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={send} className="flex flex-col gap-4">
          <div className="flex flex-wrap gap-2.5">
            <Select aria-label="Method" value={method} onValueChange={setMethod} options={METHODS} className="w-28" />
            <label htmlFor="tr-path" className="sr-only">
              Path
            </label>
            <Input
              id="tr-path"
              value={path}
              onChange={(e) => setPath(e.target.value)}
              className="flex-[1_1_240px] font-mono"
              placeholder="/api/faults/test"
            />
          </div>
          {method !== 'GET' ? (
            <Field label="Body" htmlFor="tr-body" hint="Sent as application/json.">
              <Textarea
                id="tr-body"
                value={body}
                onChange={(e) => setBody(e.target.value)}
                rows={5}
                className="font-mono text-[13px]"
                placeholder='{"device": "SL-GW-0217", "type": "fault"}'
              />
            </Field>
          ) : null}
          {invoke.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(invoke.error)}
            </p>
          ) : null}
          {result ? (
            <div className="flex flex-col gap-2" aria-live="polite">
              <div className="text-[13px]">
                <span className={ok ? 'font-semibold text-success' : 'font-semibold text-destructive'}>
                  {result.status}
                </span>{' '}
                <span className="text-muted-foreground">
                  · {result.ms} ms{result.contentType ? ` · ${result.contentType}` : ''}
                </span>
              </div>
              <pre className="m-0 max-h-64 overflow-auto rounded-lg bg-navy px-3.5 py-3 font-mono text-xs leading-relaxed whitespace-pre-wrap break-all text-[#E5EAEE]">
                {result.body || '(empty body)'}
              </pre>
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Close
            </Button>
            <Button type="submit" disabled={invoke.isPending || !path.startsWith('/')}>
              {invoke.isPending ? 'Sending…' : 'Send'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Make an older (or newer) version the live one. */
export function ActivateDialog({
  worker,
  version,
  onOpenChange,
}: {
  worker: Worker
  version: WorkerVersion | null
  onOpenChange: (open: boolean) => void
}) {
  const activate = useActivateWorkerVersion()
  const back = version && worker.active_version !== null && version.number < worker.active_version
  return (
    <Dialog
      open={!!version}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) activate.reset()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            {back ? 'Roll back' : 'Switch'} to v{version?.number}?
          </DialogTitle>
          <DialogDescription asChild>
            <div className="flex flex-col gap-2">
              <p className="m-0">
                New runs use v{version?.number} straight away; runs already going finish on v
                {worker.active_version}.
              </p>
              {version ? (
                <p className="m-0 text-[13px]">
                  <span className="font-mono">v{version.number}</span>
                  {version.message ? ` · ${version.message}` : ''} · deployed{' '}
                  {formatDateTime(version.created_at)} by {version.deployed_by}
                </p>
              ) : null}
            </div>
          </DialogDescription>
        </DialogHeader>
        {activate.error ? (
          <p className="m-0 text-[13px] text-destructive" role="alert">
            {errorMessage(activate.error)}
          </p>
        ) : null}
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            disabled={activate.isPending || !version}
            onClick={async () => {
              if (!version) return
              try {
                await activate.mutateAsync({ slug: worker.project, name: worker.name, number: version.number })
                onOpenChange(false)
              } catch {
                // shown above
              }
            }}
          >
            {activate.isPending ? 'Switching…' : `Use v${version?.number}`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function intOrNull(v: string) {
  const n = Number.parseInt(v, 10)
  return Number.isFinite(n) ? n : null
}

/** Limits, queue and whether it runs at all. */
export function WorkerSettingsDialog({
  worker,
  open,
  onOpenChange,
}: {
  worker: Worker
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const put = usePutWorker()
  const [memory, setMemory] = useState(String(worker.memory_mb))
  const [timeout, setTimeoutSecs] = useState(String(worker.timeout_secs))
  const [concurrency, setConcurrency] = useState(String(worker.concurrency))
  const [queue, setQueue] = useState(worker.queue ?? '')
  const [enabled, setEnabled] = useState(worker.enabled)

  const m = intOrNull(memory)
  const t = intOrNull(timeout)
  const c = intOrNull(concurrency)
  const errors = {
    memory: m === null || m < 8 || m > 4096 ? '8 to 4096 MB' : null,
    timeout: t === null || t < 1 || t > 3600 ? '1 to 3600 seconds' : null,
    concurrency: c === null || c < 1 || c > 1000 ? '1 to 1000' : null,
  }
  const valid = !errors.memory && !errors.timeout && !errors.concurrency

  async function save(e: React.FormEvent) {
    e.preventDefault()
    if (!valid || m === null || t === null || c === null) return
    try {
      await put.mutateAsync({
        slug: worker.project,
        name: worker.name,
        body: { memory_mb: m, timeout_secs: t, concurrency: c, queue: queue.trim(), enabled },
      })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Worker settings</DialogTitle>
          <DialogDescription>Changes apply to the next run.</DialogDescription>
        </DialogHeader>
        <form onSubmit={save} className="flex flex-col gap-4">
          <div className="grid grid-cols-[repeat(auto-fit,minmax(140px,1fr))] gap-3">
            <Field label="Memory (MB)" htmlFor="ws-mem" error={errors.memory}>
              <Input id="ws-mem" inputMode="numeric" value={memory} onChange={(e) => setMemory(e.target.value)} />
            </Field>
            <Field label="Time limit (s)" htmlFor="ws-time" error={errors.timeout}>
              <Input id="ws-time" inputMode="numeric" value={timeout} onChange={(e) => setTimeoutSecs(e.target.value)} />
            </Field>
            <Field label="At once" htmlFor="ws-conc" error={errors.concurrency}>
              <Input id="ws-conc" inputMode="numeric" value={concurrency} onChange={(e) => setConcurrency(e.target.value)} />
            </Field>
          </div>
          <Field
            label="Queue"
            htmlFor="ws-queue"
            hint="Jobs on this project queue run the worker's jobs export. Leave empty for none."
          >
            <Input id="ws-queue" value={queue} onChange={(e) => setQueue(e.target.value)} className="font-mono" />
          </Field>
          <div className="flex items-center justify-between gap-4">
            <label htmlFor="ws-enabled" className="font-semibold text-heading">
              Running
              <span className="block text-[13px] font-normal text-muted-foreground">
                Off: it stops answering requests and taking jobs.
              </span>
            </label>
            <Switch id="ws-enabled" checked={enabled} onCheckedChange={setEnabled} />
          </div>
          {put.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!valid || put.isPending}>
              {put.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
