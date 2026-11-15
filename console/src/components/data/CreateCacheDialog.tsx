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
import { Field } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { errorMessage } from '@/lib/api'
import { useCreateCache, useProjects } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'

export function CreateCacheDialog({
  open,
  onOpenChange,
  taken,
  onCreated,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Projects that already have a cache. */
  taken: string[]
  onCreated: (slug: string) => void
}) {
  const projects = useProjects()
  const create = useCreateCache()
  // On a project's page the cache is that project's.
  const scoped = useProjectSlug()
  const [chosen, setProject] = useState('')
  const project = scoped ?? chosen
  const free = (projects.data ?? []).filter((p) => !taken.includes(p.slug))

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setProject('')
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!project) return
    const ok = await create.mutateAsync(project).catch(() => null)
    if (ok) {
      close(false)
      onCreated(project)
    }
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[520px]">
        <DialogHeader>
          <DialogTitle>Add a cache</DialogTitle>
          <DialogDescription>
            A Valkey user for the project. It may use only keys and pub/sub channels that start
            with the project slug and a colon, and no admin commands.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          {scoped ? null : (
            <Field label="Project" htmlFor="cache-project">
              <Select
                id="cache-project"
                value={project}
                onValueChange={setProject}
                placeholder={free.length ? 'Choose…' : 'Every project has one'}
                disabled={!free.length}
                options={free.map((p) => ({ value: p.slug, label: p.name }))}
              />
            </Field>
          )}
          {project ? (
            <p className="m-0 text-[13px] text-subtle">
              User <span className="font-mono text-heading">{project}</span>, keys{' '}
              <span className="font-mono text-heading">{project}:*</span>
            </p>
          ) : null}
          {create.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending || !project}>
              {create.isPending ? 'Adding…' : 'Add cache'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
