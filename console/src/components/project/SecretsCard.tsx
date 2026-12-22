import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Button } from '@/components/ui/button'
import { Card, CardHeader, CardTitle } from '@/components/ui/card'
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
import { errorMessage, type SecretInfo } from '@/lib/api'
import { useDeleteSecret, usePutSecret, useSecrets } from '@/lib/queries'
import { secretNameError } from '@/lib/validate'

import { SecureSwitch } from './ValueKind'
import { ValuesTable } from './ValuesTable'

/** Add a value apps read while they run, or change one when `editing` is given. */
function AppValueDialog({
  slug,
  editing,
  open,
  onOpenChange,
}: {
  slug: string
  editing: SecretInfo | null
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const put = usePutSecret(slug)
  const [name, setName] = useState(editing?.name ?? '')
  const [value, setValue] = useState(editing && !editing.secret ? (editing.value ?? '') : '')
  const [secret, setSecret] = useState(editing?.secret ?? true)
  const [touched, setTouched] = useState(false)
  const nameErr = editing ? null : secretNameError(name)
  const valueErr = value ? null : 'Enter a value.'

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (nameErr || valueErr) return
    try {
      await put.mutateAsync({ name, value, secret })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{editing ? `Change ${editing.name}` : 'Add a value for apps'}</DialogTitle>
          <DialogDescription>
            Apps and Floor services read it while they run, with <code>cx.secret</code>. A change
            is read the next time they ask, with no deploy.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Name" htmlFor="av-name" error={touched ? nameErr : null}>
            <Input
              id="av-name"
              value={name}
              onChange={(e) => setName(e.target.value.toUpperCase())}
              disabled={!!editing}
              className="font-mono"
              placeholder="SMTP_PASSWORD"
              autoFocus={!editing}
              autoComplete="off"
            />
          </Field>
          <Field
            label="Value"
            htmlFor="av-value"
            error={touched ? valueErr : null}
            hint={editing?.secret ? "Type the new value: the old one is secret and can't be shown." : undefined}
          >
            <Textarea
              id="av-value"
              data-agent-secret={secret ? '' : undefined}
              value={value}
              onChange={(e) => setValue(e.target.value)}
              rows={3}
              className="font-mono text-[13px]"
              autoComplete="off"
              spellCheck={false}
              autoFocus={!!editing}
            />
          </Field>
          <SecureSwitch checked={secret} onCheckedChange={setSecret} />
          {put.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={put.isPending}>
              {put.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Values, secret or plain, that apps and Floor services read while they run. */
export function SecretsCard({ slug }: { slug: string }) {
  const values = useSecrets(slug)
  const del = useDeleteSecret(slug)
  const [adding, setAdding] = useState(false)
  const [editing, setEditing] = useState<SecretInfo | null>(null)
  const [removing, setRemoving] = useState<SecretInfo | null>(null)
  const list = values.data ?? []

  return (
    <Card aria-labelledby="pd-secrets" className="overflow-hidden">
      <CardHeader className="flex-nowrap">
        <div className="flex min-w-0 flex-col gap-0.5">
          <CardTitle id="pd-secrets">For apps</CardTitle>
          <span className="text-[13px] text-muted-foreground">Values apps and Floor’s services read while they run. A change needs no deploy.</span>
        </div>
        <Button size="sm" variant="secondary" className="shrink-0" onClick={() => setAdding(true)}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Add
        </Button>
      </CardHeader>
      {values.error ? (
        <p className="m-0 px-4 py-4 text-[14px] text-destructive" role="alert">
          {errorMessage(values.error)}
        </p>
      ) : values.isPending ? (
        <SkeletonRows rows={3} />
      ) : list.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">None yet.</p>
      ) : (
        <ValuesTable
          rows={list.map((v) => ({ ...v, key: v.name, note: v.version > 1 ? `v${v.version}` : undefined }))}
          onEdit={(k) => setEditing(list.find((v) => v.name === k) ?? null)}
          onRemove={(k) => setRemoving(list.find((v) => v.name === k) ?? null)}
        />
      )}
      {adding ? <AppValueDialog slug={slug} editing={null} open onOpenChange={setAdding} /> : null}
      {editing ? (
        <AppValueDialog
          key={editing.name}
          slug={slug}
          editing={editing}
          open
          onOpenChange={(o) => !o && setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? ''}?`}
        description="Anything that reads it will get nothing until it's set again. This can't be undone."
        confirmLabel="Remove"
        onConfirm={() => del.mutateAsync(removing?.name ?? '')}
      />
    </Card>
  )
}
