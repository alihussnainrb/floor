import { useState } from 'react'
import type * as React from 'react'
import { useNavigate } from 'react-router'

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
import { errorMessage } from '@/lib/api'
import { useCreateProject } from '@/lib/queries'
import { hostnameError, parseHostnames, slugError } from '@/lib/validate'

export function CreateProjectDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const navigate = useNavigate()
  const create = useCreateProject()
  const [slug, setSlug] = useState('')
  const [name, setName] = useState('')
  const [hosts, setHosts] = useState('')
  const [touched, setTouched] = useState(false)

  const hostnames = parseHostnames(hosts)
  const errors = {
    slug: slugError(slug),
    name: name.trim() ? null : 'Give the project a name.',
    hosts: hostnames.map(hostnameError).find(Boolean) ?? null,
  }
  const invalid = Object.values(errors).some(Boolean)

  function reset() {
    setSlug('')
    setName('')
    setHosts('')
    setTouched(false)
    create.reset()
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (invalid) return
    const project = await create
      .mutateAsync({ slug, name: name.trim(), hostnames })
      .catch(() => null)
    if (project) {
      onOpenChange(false)
      reset()
      navigate(`/projects/${project.slug}`)
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) reset()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New project</DialogTitle>
          <DialogDescription>
            One project per product. The slug becomes its MQTT prefix, media path, storage prefix
            and KV namespace, so keep it short.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field
            label="Slug"
            htmlFor="np-slug"
            hint="For example sac, stc, sl or parking. It can't be changed later."
            error={touched ? errors.slug : null}
          >
            <Input
              id="np-slug"
              value={slug}
              onChange={(e) => setSlug(e.target.value.trim().toLowerCase())}
              className="font-mono"
              placeholder="parking"
              autoFocus
              aria-invalid={touched && !!errors.slug}
            />
          </Field>
          <Field label="Name" htmlFor="np-name" error={touched ? errors.name : null}>
            <Input
              id="np-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Smart Parking"
              aria-invalid={touched && !!errors.name}
            />
          </Field>
          <Field
            label="Hostnames (optional)"
            htmlFor="np-hosts"
            hint="One per line or comma-separated. Each hostname can belong to only one project."
            error={touched ? errors.hosts : null}
          >
            <Textarea
              id="np-hosts"
              value={hosts}
              onChange={(e) => setHosts(e.target.value)}
              placeholder="parking.inlights.ai"
              className="min-h-20"
              aria-invalid={touched && !!errors.hosts}
            />
          </Field>
          {create.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? 'Creating…' : 'Create project'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
