import { XIcon } from 'lucide-react'
import { useState } from 'react'
import type * as React from 'react'

import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { errorMessage, type Project, type RoleDef } from '@/lib/api'
import { useAllRoleDefs, useSetRoleDefs } from '@/lib/queries'

const roleOk = (r: string) => /^[a-z][a-z0-9_-]{0,31}$/.test(r)

/** One project's roles. `titled` shows "Roles" (on the project's own page) instead of the project. */
export function ProjectRoles({ project, saved, titled }: { project: Project; saved: RoleDef[]; titled?: boolean }) {
  const set = useSetRoleDefs(project.slug)
  const [draft, setDraft] = useState<RoleDef[] | null>(null)
  const [newRole, setNewRole] = useState('')
  const [newError, setNewError] = useState<string | null>(null)
  const roles = draft ?? saved
  const removed = saved.filter((s) => !roles.some((r) => r.role === s.role))

  function edit(next: RoleDef[]) {
    setDraft(next)
    set.reset()
  }

  function add(e: React.FormEvent) {
    e.preventDefault()
    const role = newRole.trim().toLowerCase()
    if (!roleOk(role)) {
      setNewError("Lowercase letters, digits, '_' and '-', starting with a letter.")
      return
    }
    if (roles.some((r) => r.role === role)) {
      setNewError('That role already exists.')
      return
    }
    edit([...roles, { role, description: '' }])
    setNewRole('')
    setNewError(null)
  }

  async function save() {
    if (!draft) return
    const ok = await set
      .mutateAsync(draft)
      .then(() => true)
      .catch(() => false)
    if (ok) setDraft(null)
  }

  return (
    <Card>
      <CardHeader>
        {titled ? (
          <div className="flex flex-col gap-0.5">
            <CardTitle>Roles</CardTitle>
            <CardDescription>
              Floor puts a person&apos;s role into their sign-in; the app decides what each role may do.
            </CardDescription>
          </div>
        ) : (
          <div className="flex items-center gap-3">
            <ProjectAvatar slug={project.slug} />
            <div>
              <CardTitle>{project.name}</CardTitle>
              <CardDescription className="font-mono">{project.slug}</CardDescription>
            </div>
          </div>
        )}
        {draft ? (
          <div className="flex gap-2">
            <Button variant="secondary" size="sm" onClick={() => setDraft(null)}>
              Discard
            </Button>
            <Button size="sm" onClick={save} disabled={set.isPending}>
              {set.isPending ? 'Saving…' : 'Save roles'}
            </Button>
          </div>
        ) : null}
      </CardHeader>
      <CardContent className="flex flex-col gap-3">
        {roles.length === 0 ? (
          <p className="m-0 text-[14px] text-subtle">
            No roles yet. Add the roles this product understands, e.g. admin, operator, viewer.
          </p>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {roles.map((r, i) => (
              <li
                key={r.role}
                className="flex items-center gap-3 border-b border-divider py-2 last:border-b-0"
              >
                <span className="w-32 shrink-0 font-mono text-[13px] text-heading">{r.role}</span>
                <label htmlFor={`rd-${project.slug}-${r.role}`} className="sr-only">
                  Description of {r.role}
                </label>
                <Input
                  id={`rd-${project.slug}-${r.role}`}
                  value={r.description}
                  placeholder="What can this role do?"
                  onChange={(e) =>
                    edit(roles.map((x, j) => (j === i ? { ...x, description: e.target.value } : x)))
                  }
                  className="py-1.5 text-[14px]"
                />
                <button
                  type="button"
                  onClick={() => edit(roles.filter((_, j) => j !== i))}
                  className="cursor-pointer rounded-sm p-1.5 text-muted-foreground hover:bg-destructive-bg hover:text-destructive"
                  title={`Remove ${r.role}`}
                >
                  <XIcon className="size-4" aria-hidden="true" />
                  <span className="sr-only">Remove {r.role}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <form onSubmit={add} className="flex flex-wrap items-start gap-2">
          <label htmlFor={`new-role-${project.slug}`} className="sr-only">
            New role for {project.name}
          </label>
          <Input
            id={`new-role-${project.slug}`}
            value={newRole}
            onChange={(e) => setNewRole(e.target.value)}
            placeholder="new role"
            className="max-w-[200px] py-1.5 font-mono text-[13px]"
          />
          <Button type="submit" variant="secondary" size="sm">
            Add role
          </Button>
          {newError ? (
            <p className="m-0 w-full text-[14px] text-destructive" role="alert">
              {newError}
            </p>
          ) : null}
        </form>
        {removed.length > 0 ? (
          <p className="m-0 rounded-lg border border-warning-border bg-warning-bg px-3 py-2 text-[14px] text-warning-ink">
            Saving removes {removed.map((r) => r.role).join(', ')}. That's refused while the project's users hold{' '}
            {removed.length === 1 ? 'it' : 'one of them'}: give them another role first.
          </p>
        ) : null}
        {set.error ? (
          <p className="m-0 text-[14px] text-destructive" role="alert">
            {errorMessage(set.error)}
          </p>
        ) : null}
      </CardContent>
    </Card>
  )
}

export function RolesTab() {
  const { projects, roleDefs, isPending, error } = useAllRoleDefs()

  return (
    <>
      <p className="m-0 max-w-[720px] text-subtle">
        Each project declares its roles. Floor puts a user's role into their sign-in token; the
        product decides what each role may do.
      </p>
      {error ? (
        <p className="m-0 text-destructive">{errorMessage(error)}</p>
      ) : isPending ? (
        <p className="m-0 text-muted-foreground">Loading roles…</p>
      ) : projects.length === 0 ? (
        <p className="m-0 text-subtle">Create a project first; roles belong to projects.</p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(440px,100%),1fr))] gap-4">
          {projects.map((p) => (
            <ProjectRoles key={p.slug} project={p} saved={roleDefs[p.slug] ?? []} />
          ))}
        </div>
      )}
    </>
  )
}
