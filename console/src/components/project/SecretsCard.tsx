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
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage, type SecretInfo } from '@/lib/api'
import { useDeleteSecret, usePutSecret, useSecrets } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'
import { secretNameError } from '@/lib/validate'

import { KindBadge, SecureSwitch, ShownValue } from './ValueKind'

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
      <CardHeader className="flex-wrap">
        <div className="flex flex-col gap-0.5">
          <CardTitle id="pd-secrets">For apps</CardTitle>
          <span className="text-[14px] text-subtle">
            Values that apps and Floor services read while they run.
          </span>
        </div>
        <Button size="sm" onClick={() => setAdding(true)}>
          Add
        </Button>
      </CardHeader>
      {values.error ? (
        <p className="m-0 px-5 pb-4 text-destructive" role="alert">
          {errorMessage(values.error)}
        </p>
      ) : values.isPending ? (
        <p className="m-0 px-5 pb-4 text-[14px] text-muted-foreground">Loading…</p>
      ) : list.length === 0 ? (
        <p className="m-0 px-5 pb-4 text-[14px] text-subtle">Nothing for apps yet.</p>
      ) : (
        <Table stackBelow={700} className="text-[14px]">
          <TableHeader>
            <tr>
              <TableHead>Name</TableHead>
              <TableHead>Kind</TableHead>
              <TableHead>Value</TableHead>
              <TableHead>Changed</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {list.map((v) => (
              <TableRow key={v.name}>
                <TableCell className="font-mono break-all text-heading">{v.name}</TableCell>
                <TableCell>
                  <KindBadge secret={v.secret} />
                </TableCell>
                <TableCell>
                  <ShownValue secret={v.secret} value={v.value} />
                </TableCell>
                <TableCell className="text-subtle">
                  {formatWhen(v.updated_at)} · v{v.version}
                </TableCell>
                <TableCell data-actions>
                  <div className="flex justify-end gap-2">
                    <Button size="sm" variant="secondary" onClick={() => setEditing(v)}>
                      {v.secret ? 'Replace' : 'Change'}
                    </Button>
                    <Button size="sm" variant="danger-outline" onClick={() => setRemoving(v)}>
                      Remove
                    </Button>
                  </div>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      <p className="m-0 border-t border-divider px-5 py-3 text-[14px] text-muted-foreground">
        A change is read the next time an app asks for the value, with no deploy.
      </p>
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
