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
import { type DeployVariable, errorMessage } from '@/lib/api'
import { useDeleteDeployVariable, useDeployVariables, usePutDeployVariable } from '@/lib/queries'

import { SecureSwitch } from './ValueKind'
import { ValuesTable } from './ValuesTable'

function VariableDialog({
  slug,
  editing,
  open,
  onOpenChange,
}: {
  slug: string
  editing: DeployVariable | null
  open: boolean
  onOpenChange: (o: boolean) => void
}) {
  const put = usePutDeployVariable()
  const [name, setName] = useState(editing?.name ?? '')
  const [env] = useState<string>(editing?.environment ?? 'all')
  const [value, setValue] = useState(editing?.secret ? '' : (editing?.value ?? ''))
  const [secret, setSecret] = useState(editing?.secret ?? false)
  const nameOk = /^[A-Z_][A-Z0-9_]{0,63}$/.test(name) && !name.startsWith('FLOOR_') && name !== 'PORT'

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!nameOk) return
    try {
      await put.mutateAsync({ slug, environment: env, name, value, secret })
      onOpenChange(false)
    } catch {
      // shown below
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{editing ? `Change ${editing.name}` : 'Add a value for deploys'}</DialogTitle>
          <DialogDescription>
            Apps and sites get it as an environment variable on their next deploy.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-1 gap-3">
            <Field
              label="Name"
              htmlFor="dv-name"
              error={name && !nameOk ? 'UPPER_CASE; FLOOR_… and PORT are set by Floor' : null}
            >
              <Input
                id="dv-name"
                value={name}
                onChange={(e) => setName(e.target.value.toUpperCase())}
                disabled={!!editing}
                className="font-mono"
                autoFocus={!editing}
              />
            </Field>
          </div>
          <Field
            label="Value"
            htmlFor="dv-value"
            hint={editing?.secret ? "Type the new value: the old one is secret and can't be shown." : undefined}
          >
            <Textarea
              id="dv-value"
              data-agent-secret={secret ? '' : undefined}
              value={value}
              onChange={(e) => setValue(e.target.value)}
              rows={3}
              className="font-mono text-[13px]"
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
            <Button type="submit" disabled={!nameOk || put.isPending}>
              {put.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

/** What the project's apps and sites get when they deploy, per environment. */
export function DeployVariablesCard({ slug }: { slug: string }) {
  const vars = useDeployVariables(slug)
  const del = useDeleteDeployVariable()
  const [editing, setEditing] = useState<DeployVariable | null>(null)
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<DeployVariable | null>(null)
  const list = vars.data ?? []

  return (
    <Card aria-labelledby="pv-vars" className="overflow-hidden">
      <CardHeader className="flex-nowrap">
        <div className="flex min-w-0 flex-col gap-0.5">
          <CardTitle id="pv-vars">For deploys</CardTitle>
          <span className="text-[13px] text-muted-foreground">Environment variables for apps and sites. A change reaches them on their next deploy.</span>
        </div>
        <Button size="sm" variant="secondary" className="shrink-0" onClick={() => setAdding(true)}>
          <PlusIcon className="size-4" aria-hidden="true" />
          Add
        </Button>
      </CardHeader>
      {vars.error ? (
        <p className="m-0 px-4 py-4 text-[14px] text-destructive" role="alert">
          {errorMessage(vars.error)}
        </p>
      ) : vars.isPending ? (
        <SkeletonRows rows={3} />
      ) : list.length === 0 ? (
        <p className="m-0 px-4 py-4 text-[14px] text-muted-foreground">None yet.</p>
      ) : (
        <ValuesTable
          rows={list.map((v) => ({ ...v, key: `${v.environment}/${v.name}` }))}
          onEdit={(k) => setEditing(list.find((v) => `${v.environment}/${v.name}` === k) ?? null)}
          onRemove={(k) => setRemoving(list.find((v) => `${v.environment}/${v.name}` === k) ?? null)}
        />
      )}
      {adding ? <VariableDialog slug={slug} editing={null} open onOpenChange={setAdding} /> : null}
      {editing ? (
        <VariableDialog
          key={`${editing.environment}/${editing.name}`}
          slug={slug}
          editing={editing}
          open
          onOpenChange={(o) => !o && setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={!!removing}
        onOpenChange={(o) => !o && setRemoving(null)}
        title={`Remove ${removing?.name ?? ''}?`}
        description="Apps and sites lose it on their next deploy."
        confirmLabel="Remove"
        onConfirm={() =>
          removing ? del.mutateAsync({ slug, environment: removing.environment, name: removing.name }) : Promise.resolve()
        }
      />
    </Card>
  )
}
