import { useState } from 'react'
import type * as React from 'react'

import { SecretOnce } from '@/components/SecretOnce'
import { EventPicker } from '@/components/webhooks/shared'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Field, Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage, type WebhookEndpoint, type WebhookSecret } from '@/lib/api'
import { useCreateWebhook, useProjects, useUpdateWebhook } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'

export const SEALED_NOTE =
  'Store it in the product backend now. Floor keeps it sealed for signing and shows it only this once.'

function urlProblem(url: string) {
  if (!url) return null
  try {
    const u = new URL(url)
    if (u.protocol !== 'https:' && u.protocol !== 'http:') return 'Use an http(s) URL.'
    return null
  } catch {
    return 'Use a full URL, like https://lights.example.com/api/floor/events'
  }
}

/** The secret right after creating an endpoint or rotating its secret. */
export function SecretDialog({
  open,
  result,
  title,
  description,
  onClose,
}: {
  open: boolean
  result: WebhookSecret | null
  title: string
  description: React.ReactNode
  onClose: () => void
}) {
  return (
    <Dialog open={open} onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        {result ? <SecretOnce secret={result.secret} note={SEALED_NOTE} /> : null}
        <p className="m-0 text-[14px] text-subtle">
          Check each request: HMAC-SHA256 of <span className="font-mono">{'<t>.<body>'}</span> with
          this secret must equal the <span className="font-mono">v1</span> value in the{' '}
          <span className="font-mono">Floor-Signature</span> header. Reject timestamps older than
          5 minutes.
        </p>
        <DialogFooter>
          <Button onClick={onClose}>Done</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Mount with a fresh `key` per opening: the form starts empty without clearing while it fades out. */
export function AddEndpointDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  onCreated: (result: WebhookSecret) => void
}) {
  const projects = useProjects()
  const create = useCreateWebhook()
  // On a project's page the endpoint is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const [url, setUrl] = useState('')
  const [description, setDescription] = useState('')
  const [events, setEvents] = useState<string[]>([])
  const problem = urlProblem(url)
  const ready = project && url && !problem

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!ready) return
    const res = await create
      .mutateAsync({ slug: project, body: { url, description, events } })
      .catch(() => null)
    if (res) {
      onOpenChange(false)
      onCreated(res)
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Add endpoint</DialogTitle>
          <DialogDescription>
            Floor posts each event as JSON to this URL, signed with a secret you&apos;ll see next.
            A 2xx answer within 10 seconds counts as delivered.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          {scoped ? null : (
            <Field label="Project" htmlFor="wh-project">
              <Select
                id="wh-project"
                value={project}
                onValueChange={setProject}
                placeholder="Choose…"
                options={(projects.data ?? []).map((p) => ({ value: p.slug, label: `${p.slug} · ${p.name}` }))}
              />
            </Field>
          )}
          <Field label="URL" htmlFor="wh-url" error={problem}>
            <Input
              id="wh-url"
              value={url}
              onChange={(e) => setUrl(e.target.value.trim())}
              placeholder="https://lights.example.com/api/floor/events"
              className="font-mono"
            />
          </Field>
          <Field label="Description" htmlFor="wh-desc">
            <Input
              id="wh-desc"
              value={description}
              maxLength={200}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="Street-lights backend"
            />
          </Field>
          <EventPicker idPrefix="wh-new" value={events} onChange={setEvents} />
          {create.error ? <Alert tone="danger">{errorMessage(create.error)}</Alert> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={!ready || create.isPending}>
              {create.isPending ? 'Adding…' : 'Add endpoint'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function EditEndpointDialog({
  endpoint,
  onOpenChange,
}: {
  endpoint: WebhookEndpoint | null
  onOpenChange: (open: boolean) => void
}) {
  return (
    <Dialog open={!!endpoint} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[560px]">
        {endpoint ? (
          <EditForm key={endpoint.id} endpoint={endpoint} close={() => onOpenChange(false)} />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

function EditForm({ endpoint, close }: { endpoint: WebhookEndpoint; close: () => void }) {
  const update = useUpdateWebhook()
  const [url, setUrl] = useState(endpoint.url)
  const [description, setDescription] = useState(endpoint.description)
  const [events, setEvents] = useState(endpoint.events)
  const problem = urlProblem(url)

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!url || problem) return
    const ok = await update
      .mutateAsync({ slug: endpoint.project, id: endpoint.id, body: { url, description, events } })
      .catch(() => null)
    if (ok) close()
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>Edit endpoint</DialogTitle>
        <DialogDescription>
          Deliveries already queued go to the new URL. The signing secret stays the same.
        </DialogDescription>
      </DialogHeader>
      <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
        <Field label="URL" htmlFor="wh-edit-url" error={problem}>
          <Input
            id="wh-edit-url"
            value={url}
            onChange={(e) => setUrl(e.target.value.trim())}
            className="font-mono"
          />
        </Field>
        <Field label="Description" htmlFor="wh-edit-desc">
          <Input
            id="wh-edit-desc"
            value={description}
            maxLength={200}
            onChange={(e) => setDescription(e.target.value)}
          />
        </Field>
        <EventPicker idPrefix="wh-edit" value={events} onChange={setEvents} />
        {update.error ? <Alert tone="danger">{errorMessage(update.error)}</Alert> : null}
        <DialogFooter>
          <Button variant="secondary" onClick={close}>
            Cancel
          </Button>
          <Button type="submit" disabled={!url || !!problem || update.isPending}>
            {update.isPending ? 'Saving…' : 'Save'}
          </Button>
        </DialogFooter>
      </form>
    </>
  )
}
