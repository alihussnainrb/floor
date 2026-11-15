import { useState } from 'react'
import type * as React from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { Badge } from '@/components/ui/badge'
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
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table'
import { type DeployVariable, errorMessage } from '@/lib/api'
import { useDeleteDeployVariable, useDeployVariables, usePutDeployVariable } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

const ENVS = [
  { value: 'all', label: 'Everywhere' },
  { value: 'production', label: 'Production' },
  { value: 'preview', label: 'Previews' },
]
const envName = (e: string) => ENVS.find((x) => x.value === e)?.label ?? e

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
  const [env, setEnv] = useState<string>(editing?.environment ?? 'all')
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
          <DialogTitle>{editing ? `Change ${editing.name}` : 'Add a variable'}</DialogTitle>
          <DialogDescription>Apps and sites get it as an environment variable on their next deploy.</DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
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
            <Field label="Goes to" htmlFor="dv-env">
              <Select id="dv-env" value={env} onValueChange={setEnv} options={ENVS} disabled={!!editing} />
            </Field>
          </div>
          <Field
            label="Value"
            htmlFor="dv-value"
            hint={editing?.secret ? "A secret: type the new value; the old one can't be shown." : undefined}
          >
            <Textarea
              id="dv-value"
              value={value}
              onChange={(e) => setValue(e.target.value)}
              rows={3}
              className="font-mono text-[13px]"
              autoFocus={!!editing}
            />
          </Field>
          <label className="flex items-center gap-3 text-[13px]">
            <Switch checked={secret} onCheckedChange={setSecret} />
            <span>
              <span className="font-semibold text-heading">Secret</span>
              <span className="block text-muted-foreground">Can&apos;t be shown again after saving.</span>
            </span>
          </label>
          {put.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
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
      <CardHeader className="flex-wrap">
        <div className="flex flex-col gap-0.5">
          <CardTitle id="pv-vars">For deploys</CardTitle>
          <span className="text-[13px] text-subtle">Apps and sites get these when they deploy.</span>
        </div>
        <Button size="sm" onClick={() => setAdding(true)}>
          Add a variable
        </Button>
      </CardHeader>
      {vars.error ? (
        <p className="m-0 px-5 pb-4 text-destructive">{errorMessage(vars.error)}</p>
      ) : vars.isPending ? (
        <p className="m-0 px-5 pb-4 text-[13px] text-muted-foreground">Loading…</p>
      ) : list.length === 0 ? (
        <p className="m-0 px-5 pb-4 text-[13px] text-subtle">No variables yet.</p>
      ) : (
        <Table stackBelow={700} className="text-[13px]">
          <TableHeader>
            <tr>
              <TableHead>Name</TableHead>
              <TableHead>Goes to</TableHead>
              <TableHead>Value</TableHead>
              <TableHead>Changed</TableHead>
              <TableHead>
                <span className="sr-only">Actions</span>
              </TableHead>
            </tr>
          </TableHeader>
          <TableBody>
            {list.map((v) => (
              <TableRow key={`${v.environment}/${v.name}`}>
                <TableCell className="font-mono text-heading">{v.name}</TableCell>
                <TableCell>
                  <Badge tone={v.environment === 'production' ? 'brand' : v.environment === 'preview' ? 'info' : 'neutral'}>
                    {envName(v.environment)}
                  </Badge>
                </TableCell>
                <TableCell className={v.secret ? 'text-muted-foreground' : 'font-mono break-all'}>
                  {v.secret ? "Secret, can't be shown" : v.value}
                </TableCell>
                <TableCell className="text-subtle">{formatWhen(v.updated_at)}</TableCell>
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
      <p className="m-0 border-t border-divider px-5 py-3 text-[13px] text-muted-foreground">
        Previews never get production values. A change reaches apps and sites on their next deploy.
      </p>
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
        title={`Remove ${removing?.name ?? ''} (${envName(removing?.environment ?? '')})?`}
        description="Apps and sites lose it on their next deploy."
        confirmLabel="Remove"
        onConfirm={() =>
          removing ? del.mutateAsync({ slug, environment: removing.environment, name: removing.name }) : Promise.resolve()
        }
      />
    </Card>
  )
}
