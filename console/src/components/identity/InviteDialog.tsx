import { useState } from 'react'
import type * as React from 'react'

import { LinkResult } from '@/components/identity/LinkResult'
import { ProjectAvatar } from '@/components/ProjectAvatar'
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
import { Select } from '@/components/ui/select'
import { errorMessage, type Link, type ProjectRole } from '@/lib/api'
import { useAllRoleDefs, useInvite, useOrgs } from '@/lib/queries'

const emailOk = (e: string) => /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(e.trim())

export function InviteDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const orgs = useOrgs()
  const { projects, roleDefs } = useAllRoleDefs()
  const invite = useInvite()
  const [name, setName] = useState('')
  const [email, setEmail] = useState('')
  const [org, setOrg] = useState('')
  const [role, setRole] = useState<'' | 'owner' | 'developer'>('developer')
  const [access, setAccess] = useState<Record<string, string>>({})
  const [touched, setTouched] = useState(false)
  const [result, setResult] = useState<{ link: Link; email: string } | null>(null)

  const errors = {
    name: name.trim() ? null : 'Enter their name.',
    email: emailOk(email) ? null : 'Enter a valid email address.',
  }

  function reset() {
    setName('')
    setEmail('')
    setOrg('')
    setRole('developer')
    setAccess({})
    setTouched(false)
    setResult(null)
    invite.reset()
  }

  async function submit(e: React.FormEvent) {
    e.preventDefault()
    setTouched(true)
    if (errors.name || errors.email) return
    const roles: ProjectRole[] = Object.entries(access)
      .filter(([, role]) => role)
      .map(([project, r]) => ({ project, role: r }))
    const res = await invite
      .mutateAsync({ name: name.trim(), email: email.trim(), org: org || null, team_role: org && role ? role : undefined, roles })
      .catch(() => null)
    if (res) setResult({ link: res.link, email: res.user.email })
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(o) => {
        onOpenChange(o)
        if (!o) reset()
      }}
    >
      <DialogContent className="max-w-[580px]">
        <DialogHeader>
          <DialogTitle>{result ? 'Invite created' : 'Invite a user'}</DialogTitle>
          {result ? null : (
            <DialogDescription>
              Creates their Floor account and a sign-up link that works for 7 days.
            </DialogDescription>
          )}
        </DialogHeader>

        {result ? (
          <>
            <LinkResult link={result.link} email={result.email} />
            <DialogFooter>
              <Button onClick={() => onOpenChange(false)}>Done</Button>
            </DialogFooter>
          </>
        ) : (
          <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Full name" htmlFor="inv-name" error={touched ? errors.name : null}>
                <Input
                  id="inv-name"
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  autoFocus
                />
              </Field>
              <Field label="Email" htmlFor="inv-email" error={touched ? errors.email : null}>
                <Input
                  id="inv-email"
                  type="email"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  placeholder="name@company.pk"
                />
              </Field>
            </div>
            <div className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3.5">
              <Field label="Team" htmlFor="inv-org">
                <Select
                  id="inv-org"
                  value={org}
                  onValueChange={setOrg}
                  options={[
                    { value: '', label: 'No team' },
                    ...(orgs.data ?? []).map((o) => ({ value: o.slug, label: o.name })),
                  ]}
                />
              </Field>
              <Field
                label="Console"
                htmlFor="inv-role"
                hint={org ? 'What they may do with the team’s projects.' : 'Pick a team to let them use the console.'}
              >
                <Select
                  id="inv-role"
                  value={org ? role : ''}
                  onValueChange={(v) => setRole(v as typeof role)}
                  disabled={!org}
                  options={[
                    { value: 'owner', label: 'Owner' },
                    { value: 'developer', label: 'Developer' },
                    { value: '', label: 'No console' },
                  ]}
                />
              </Field>
            </div>

            <fieldset className="m-0 rounded-lg border border-border px-3.5 pt-1 pb-3">
              <legend className="px-1.5 font-medium text-heading">Signing in to products</legend>
              {projects.length === 0 ? (
                <p className="m-0 pt-2 text-[14px] text-muted-foreground">No projects yet.</p>
              ) : (
                <div className="grid grid-cols-[1fr_180px] items-center gap-x-3 gap-y-2.5 pt-1.5">
                  {projects.map((p) => {
                    const defs = roleDefs[p.slug] ?? []
                    return (
                      <div key={p.slug} className="contents">
                        <label htmlFor={`inv-${p.slug}`} className="flex items-center gap-2.5">
                          <ProjectAvatar slug={p.slug} size="sm" />
                          {p.name}
                        </label>
                        <Select
                          id={`inv-${p.slug}`}
                          value={access[p.slug] ?? ''}
                          onValueChange={(v) => setAccess({ ...access, [p.slug]: v })}
                          disabled={defs.length === 0}
                          options={[
                            { value: '', label: defs.length ? 'No access' : 'No roles defined' },
                            ...defs.map((d) => ({ value: d.role, label: d.role })),
                          ]}
                        />
                      </div>
                    )
                  })}
                </div>
              )}
            </fieldset>

            {invite.error ? (
              <p className="m-0 text-[14px] text-destructive" role="alert">
                {errorMessage(invite.error)}
              </p>
            ) : null}
            <DialogFooter>
              <Button variant="secondary" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button type="submit" disabled={invite.isPending}>
                {invite.isPending ? 'Creating…' : 'Create invite'}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  )
}
