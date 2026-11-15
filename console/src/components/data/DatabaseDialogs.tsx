import { useState } from 'react'
import type * as React from 'react'

import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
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
import { type Database, errorMessage, type Extension } from '@/lib/api'
import { useCreateDatabase, useProjects, useUpdateDatabase } from '@/lib/queries'
import { useProjectSlug } from '@/lib/scope'

function ExtensionList({
  extensions,
  installed = [],
  chosen,
  onChange,
}: {
  extensions: Extension[]
  installed?: string[]
  chosen: string[]
  onChange: (chosen: string[]) => void
}) {
  return (
    <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
      <legend className="mb-1.5 text-[13px] font-semibold text-heading">Extensions</legend>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-2">
        {extensions.map((e) => {
          const has = installed.includes(e.name)
          const unavailable = !e.version
          const id = `ext-${e.name}`
          return (
            <div
              key={e.name}
              className="flex items-start gap-2.5 rounded-md border border-border px-3 py-2.5"
            >
              <Checkbox
                id={id}
                checked={has || chosen.includes(e.name)}
                disabled={has || unavailable}
                onCheckedChange={(c) =>
                  onChange(c === true ? [...chosen, e.name] : chosen.filter((x) => x !== e.name))
                }
                className="mt-0.5"
              />
              <label
                htmlFor={id}
                className={unavailable || has ? 'text-muted-foreground' : 'cursor-pointer'}
              >
                <span className="font-semibold text-heading">{e.label}</span>
                <br />
                <span className="text-[12px]">
                  {has ? 'Installed' : unavailable ? 'Not on this server' : `${e.name} ${e.version}`}
                </span>
              </label>
            </div>
          )
        })}
      </div>
    </fieldset>
  )
}

function limitError(value: string) {
  const n = Number(value)
  return Number.isInteger(n) && n >= 1 && n <= 500 ? null : 'Between 1 and 500.'
}

export function CreateDatabaseDialog({
  open,
  onOpenChange,
  extensions,
  taken,
  onCreated,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  extensions: Extension[]
  /** Projects that already have a database. */
  taken: string[]
  onCreated: (db: Database) => void
}) {
  const projects = useProjects()
  const create = useCreateDatabase()
  // On a project's page the database is that project's.
  const scoped = useProjectSlug()
  const [picked, setProject] = useState('')
  const project = scoped ?? picked
  const [chosen, setChosen] = useState<string[]>([])
  const [limit, setLimit] = useState('20')
  const limitProblem = limitError(limit)
  const free = (projects.data ?? []).filter((p) => !taken.includes(p.slug))

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setProject('')
      setChosen([])
      setLimit('20')
      create.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!project || limitProblem) return
    const db = await create
      .mutateAsync({ slug: project, body: { extensions: chosen, connection_limit: Number(limit) } })
      .catch(() => null)
    if (db) {
      close(false)
      onCreated(db)
    }
  }

  return (
    <Dialog open={open} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>Create a database</DialogTitle>
          <DialogDescription>
            A Postgres database named after the project, owned by its own role. The product
            connects as that role and can reach nothing else on the server.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
            {scoped ? null : (
              <Field label="Project" htmlFor="db-project">
                <Select
                  id="db-project"
                  value={project}
                  onValueChange={setProject}
                  placeholder={free.length ? 'Choose…' : 'Every project has one'}
                  disabled={!free.length}
                  options={free.map((p) => ({ value: p.slug, label: p.name }))}
                />
              </Field>
            )}
            <Field
              label="Connection limit"
              htmlFor="db-limit"
              error={limitProblem}
              hint="Pooled backends rarely need more than 20."
            >
              <Input
                id="db-limit"
                inputMode="numeric"
                value={limit}
                onChange={(e) => setLimit(e.target.value.replace(/\D/g, ''))}
              />
            </Field>
          </div>
          {project ? (
            <p className="m-0 text-[13px] text-subtle">
              Database <span className="font-mono text-heading">{project}</span>, role{' '}
              <span className="font-mono text-heading">{project}_app</span>
            </p>
          ) : null}
          <ExtensionList extensions={extensions} chosen={chosen} onChange={setChosen} />
          {create.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(create.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={create.isPending || !project || !!limitProblem}>
              {create.isPending ? 'Creating…' : 'Create database'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function EditDatabaseDialog({
  db,
  onOpenChange,
  extensions,
}: {
  db: Database | null
  onOpenChange: (open: boolean) => void
  extensions: Extension[]
}) {
  const update = useUpdateDatabase()
  const [chosen, setChosen] = useState<string[]>([])
  const [limit, setLimit] = useState<string | null>(null)
  const value = limit ?? String(db?.connection_limit ?? '')
  const limitProblem = limitError(value)

  function close(o: boolean) {
    onOpenChange(o)
    if (!o) {
      setChosen([])
      setLimit(null)
      update.reset()
    }
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    if (!db || limitProblem) return
    const n = Number(value)
    const ok = await update
      .mutateAsync({
        slug: db.project,
        body: {
          add_extensions: chosen.length ? chosen : undefined,
          connection_limit: n === db.connection_limit ? undefined : n,
        },
      })
      .catch(() => null)
    if (ok) close(false)
  }

  return (
    <Dialog open={!!db} onOpenChange={close}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle>Edit the {db?.name} database</DialogTitle>
          <DialogDescription>
            Install more extensions or change how many connections its role may open. Floor never
            removes extensions.
          </DialogDescription>
        </DialogHeader>
        <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
          <Field label="Connection limit" htmlFor="dbe-limit" error={limitProblem}>
            <Input
              id="dbe-limit"
              inputMode="numeric"
              value={value}
              onChange={(e) => setLimit(e.target.value.replace(/\D/g, ''))}
              className="max-w-40"
            />
          </Field>
          <ExtensionList
            extensions={extensions}
            installed={db?.extensions}
            chosen={chosen}
            onChange={setChosen}
          />
          {update.error ? (
            <p className="m-0 text-[13px] text-destructive" role="alert">
              {errorMessage(update.error)}
            </p>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => close(false)}>
              Cancel
            </Button>
            <Button type="submit" disabled={update.isPending || !!limitProblem}>
              {update.isPending ? 'Saving…' : 'Save'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
