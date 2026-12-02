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
import { Field, Input } from '@/components/ui/input'
import { errorMessage } from '@/lib/api'
import { useCreateOrg } from '@/lib/queries'
import { slugError } from '@/lib/validate'

/** `Capital Traffic Authority` → `capital-traffic-authority` (trimmed to 32 chars). */
function slugify(name: string) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 32)
    .replace(/-+$/, '')
}

export function NewOrgDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const create = useCreateOrg()
  const [name, setName] = useState('')
  const [slug, setSlug] = useState<string | null>(null)
  const [touched, setTouched] = useState(false)
  const finalSlug = slug ?? slugify(name)
  const errors = {
    name: name.trim() ? null : 'Enter a name.',
    slug: slugError(finalSlug),
  }

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setSlug(null)
      setTouched(false)
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (errors.name || errors.slug) return
    const ok = await create
      .mutateAsync({ slug: finalSlug, name: name.trim() })
      .then(() => true)
      .catch(() => false)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>New organization</DialogTitle>
          <DialogDescription>
            A customer such as a city authority or a housing society. Their users are grouped under
            it.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Name" htmlFor="org-name" error={touched ? errors.name : null}>
            <Input
              id="org-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Capital Traffic Authority"
              autoFocus
            />
          </Field>
          <Field
            label="Slug"
            htmlFor="org-slug"
            hint="Short ID used in the API and CLI."
            error={touched ? errors.slug : null}
          >
            <Input
              id="org-slug"
              value={finalSlug}
              onChange={(e) => setSlug(e.target.value.trim().toLowerCase())}
              className="font-mono"
            />
          </Field>
          {create.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {create.isPending ? 'Creating…' : 'Create organization'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
