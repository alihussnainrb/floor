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
  const [operator, setOperator] = useState(false)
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
    setOperator(false)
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
      .map(([project, role]) => ({ project, role }))
    const res = await invite
      .mutateAsync({ name: name.trim(), email: email.trim(), org: org || null, operator, roles })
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
              Creates their InLights account and a sign-up link that works for 7 days.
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
              <Field label="Organization" htmlFor="inv-org">
                <Select id="inv-org" value={org} onChange={(e) => setOrg(e.target.value)}>
                  <option value="">None</option>
                  {orgs.data?.map((o) => (
                    <option key={o.slug} value={o.slug}>
                      {o.name}
                    </option>
                  ))}
                </Select>
              </Field>
            </div>
            <Field label="Email" htmlFor="inv-email" error={touched ? errors.email : null}>
              <Input
                id="inv-email"
                type="email"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                placeholder="name@company.pk"
              />
            </Field>

            <fieldset className="m-0 rounded-lg border border-border px-3.5 pt-1 pb-3">
              <legend className="px-1.5 font-semibold text-heading">Project access</legend>
              {projects.length === 0 ? (
                <p className="m-0 pt-2 text-[13px] text-muted-foreground">No projects yet.</p>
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
                          onChange={(e) => setAccess({ ...access, [p.slug]: e.target.value })}
                          disabled={defs.length === 0}
                        >
                          <option value="">{defs.length ? 'No access' : 'No roles defined'}</option>
                          {defs.map((d) => (
                            <option key={d.role} value={d.role}>
                              {d.role}
                            </option>
                          ))}
                        </Select>
                      </div>
                    )
                  })}
                </div>
              )}
            </fieldset>

            <label className="flex cursor-pointer items-start gap-2.5">
              <input
                type="checkbox"
                checked={operator}
                onChange={(e) => setOperator(e.target.checked)}
                className="m-0 mt-0.5 size-[18px] accent-primary"
              />
              <span>
                <span className="font-semibold text-heading">Platform operator</span>
                <br />
                <span className="text-[13px] text-muted-foreground">
                  InLights staff: can sign in to this console and manage every project.
                </span>
              </span>
            </label>

            {invite.error ? (
              <p className="m-0 text-[13px] text-destructive" role="alert">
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
