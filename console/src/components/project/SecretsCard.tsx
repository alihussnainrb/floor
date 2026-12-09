import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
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
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { errorMessage } from '@/lib/api'
import { useDeleteSecret, usePutSecret, useSecrets } from '@/lib/queries'
import { formatDateTime } from '@/lib/utils'
import { secretNameError } from '@/lib/validate'

/** Create a secret, or replace an existing one when `name` is given. */
function SecretDialog({
  slug,
  name: fixedName,
  open,
  onOpenChange,
}: {
  slug: string
  name: string | null
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const put = usePutSecret(slug)
  const [name, setName] = useState('')
  const [value, setValue] = useState('')
  const [touched, setTouched] = useState(false)
  const finalName = fixedName ?? name
  const nameErr = fixedName ? null : secretNameError(name)
  const valueErr = value ? null : 'Enter a value.'

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setName('')
      setValue('')
      setTouched(false)
      put.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (nameErr || valueErr) return
    const ok = await put
      .mutateAsync({ name: finalName, value })
      .then(() => true)
      .catch(() => false)
    if (ok) close(false)
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{fixedName ? `Replace ${fixedName}` : 'Add secret'}</DialogTitle>
          <DialogDescription>
            Values are encrypted at rest and write-only: nobody can read them back here. Floor
            services and apps read them at runtime.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          {fixedName ? null : (
            <Field label="Name" htmlFor="sd-name" error={touched ? nameErr : null}>
              <Input
                id="sd-name"
                value={name}
                onChange={(e) => setName(e.target.value.toUpperCase())}
                className="font-mono"
                placeholder="SMTP_PASSWORD"
                autoFocus
                autoComplete="off"
              />
            </Field>
          )}
          <Field label="Value" htmlFor="sd-value" error={touched ? valueErr : null}>
            <Textarea
              id="sd-value"
              data-agent-secret=""
              value={value}
              onChange={(e) => setValue(e.target.value)}
              autoComplete="off"
              spellCheck={false}
              autoFocus={!!fixedName}
            />
          </Field>
          {put.error ? (
            <p className="m-0 text-[14px] text-destructive" role="alert">
              {errorMessage(put.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={put.isPending}>
              {put.isPending ? 'Saving…' : fixedName ? 'Replace value' : 'Add secret'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** Secrets that apps and Floor services read while they run. */
export function SecretsCard({ slug }: { slug: string }) {
  const secrets = useSecrets(slug)
  const del = useDeleteSecret(slug)
  const [editing, setEditing] = useState<{ name: string | null } | null>(null)
  const [deleting, setDeleting] = useState<string | null>(null)

  return (
    <Card aria-labelledby="pd-secrets">
      <CardHeader>
        <div className="flex flex-col gap-0.5">
          <CardTitle id="pd-secrets">For apps</CardTitle>
          <span className="text-[14px] text-subtle">Secrets that apps and Floor services read while they run.</span>
        </div>
        <Button size="sm" onClick={() => setEditing({ name: null })}>
          Add a secret
        </Button>
      </CardHeader>
      <CardContent className="flex flex-col gap-2.5">
        {secrets.isPending ? (
          <p className="m-0 text-[14px] text-muted-foreground">Loading…</p>
        ) : secrets.error ? (
          <p className="m-0 text-destructive" role="alert">
            {errorMessage(secrets.error)}
          </p>
        ) : secrets.data.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">No secrets yet.</p>
        ) : (
          <Table stackBelow={440} className="text-[14px]">
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Version</TableHead>
                <TableHead>Updated</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {secrets.data.map((s) => (
                <TableRow key={s.name}>
                  <TableCell className="font-mono break-all text-heading">{s.name}</TableCell>
                  <TableCell>v{s.version}</TableCell>
                  <TableCell className="text-subtle">{formatDateTime(s.updated_at)}</TableCell>
                  <TableCell data-actions className="text-right">
                    <button
                      type="button"
                      onClick={() => setEditing({ name: s.name })}
                      aria-label={`Replace ${s.name}`}
                      className="cursor-pointer rounded-sm px-2 py-1 font-medium text-primary hover:bg-accent"
                    >
                      Replace
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleting(s.name)}
                      aria-label={`Delete ${s.name}`}
                      className="cursor-pointer rounded-sm px-2 py-1 font-medium text-destructive hover:bg-destructive-bg"
                    >
                      Delete
                    </button>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
        <p className="m-0 text-[14px] text-muted-foreground">
          Values are encrypted, and nobody can read them back here. A change reaches apps the
          next time they read the secret.
        </p>
      </CardContent>

      <SecretDialog
        slug={slug}
        name={editing?.name ?? null}
        open={editing !== null}
        onOpenChange={(o) => !o && setEditing(null)}
      />
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting}?`}
        description="Anything that reads this secret will stop working until it's set again. This can't be undone."
        confirmLabel="Delete secret"
        onConfirm={() => del.mutateAsync(deleting ?? '')}
      />
    </Card>
  )
}
