import { BookOpenIcon, UsersIcon, XIcon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { toast } from '@/components/ui/toast'
import { type AuthSettings, errorMessage, type Project, type RoleInUse } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useProjectRoles, usePutAuthSettings, useSetRoleDefs } from '@/lib/queries'
import { cn } from '@/lib/utils'

const roleOk = (r: string) => /^[a-z][a-z0-9_-]{0,31}$/.test(r)
const people = (n: number) => `${n.toLocaleString('en-GB')} ${n === 1 ? 'person' : 'people'}`

/** The project's own roles: a person holds one, in the whole app. Removing one that people hold asks which they get instead. */
export function ProjectRolesCard({ project, title, about }: { project: Project; title: string; about: string }) {
  const saved = useProjectRoles(project.slug)
  const set = useSetRoleDefs(project.slug)
  const [draft, setDraft] = useState<RoleInUse[] | null>(null)
  const [moves, setMoves] = useState<Record<string, string>>({})
  const [name, setName] = useState('')
  const [nameError, setNameError] = useState<string | null>(null)

  const before = saved.data ?? []
  const roles = draft ?? before
  const removed = before.filter((s) => !roles.some((r) => r.role === s.role))
  const toMove = removed.filter((r) => r.users > 0)
  const undecided = toMove.some((r) => !roles.some((x) => x.role === moves[r.role]))
  const edit = (next: RoleInUse[]) => {
    setDraft(next)
    set.reset()
  }
  const discard = () => {
    setDraft(null)
    setMoves({})
    set.reset()
  }

  function add(e: React.FormEvent) {
    e.preventDefault()
    const role = name.trim().toLowerCase()
    if (!roleOk(role)) return setNameError("Lowercase letters, digits, '_' and '-', starting with a letter.")
    if (roles.some((r) => r.role === role)) return setNameError('That role is here already.')
    // Taken off and put back before saving: its people never left it.
    edit([...roles, before.find((r) => r.role === role) ?? { role, description: '', users: 0 }])
    setName('')
    setNameError(null)
  }

  async function save() {
    if (!draft) return
    const replace = Object.fromEntries(toMove.map((r) => [r.role, moves[r.role]]))
    const ok = await set.mutateAsync({ roles: draft.map(({ role, description }) => ({ role, description })), replace }).then(
      () => true,
      () => false,
    )
    if (!ok) return
    discard()
    toast.success('Roles are saved')
  }

  return (
    <Card className="gap-0 overflow-hidden p-0">
      <div className="flex flex-wrap items-start justify-between gap-3 border-b border-divider px-5 py-3.5">
        <div className="flex min-w-0 flex-[1_1_260px] flex-col gap-0.5">
          <h2 className="m-0 text-[15px] font-medium text-heading">{title}</h2>
          <span className="text-[13px] text-muted-foreground">{about}</span>
        </div>
        {draft ? (
          <div className="flex gap-2">
            <Button variant="secondary" size="sm" onClick={discard}>
              Discard
            </Button>
            <Button size="sm" onClick={() => void save()} disabled={set.isPending || undecided}>
              {set.isPending ? 'Saving…' : 'Save'}
            </Button>
          </div>
        ) : null}
      </div>
      {saved.isPending ? (
        <p className="m-0 px-5 py-4 text-[14px] text-muted-foreground">Loading…</p>
      ) : saved.isLoadingError ? (
        <p className="m-0 px-5 py-4 text-[14px] text-destructive">{errorMessage(saved.error)}</p>
      ) : (
        <>
          {roles.length === 0 ? (
            <p className="m-0 px-5 py-4 text-[14px] text-muted-foreground">None yet. Add the roles your app understands, such as admin, guard or resident.</p>
          ) : (
            <ul className="m-0 flex list-none flex-col p-0">
              {roles.map((r, i) => (
                <li key={r.role} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-divider px-5 py-2.5">
                  <span className="w-28 shrink-0 truncate font-mono text-[13px] text-heading" title={r.role}>
                    {r.role}
                  </span>
                  <Input
                    className="order-last min-w-0 flex-[1_1_100%] sm:order-none sm:flex-[1_1_200px]"
                    aria-label={`What ${r.role} is for`}
                    value={r.description}
                    placeholder="What is this role for?"
                    onChange={(e) => edit(roles.map((x, j) => (j === i ? { ...x, description: e.target.value } : x)))}
                  />
                  <span className="ml-auto w-[92px] shrink-0 text-right text-[13px] text-muted-foreground tabular-nums">{people(r.users)}</span>
                  <Button variant="ghost" size="icon" aria-label={`Remove ${r.role}`} onClick={() => edit(roles.filter((_, j) => j !== i))}>
                    <XIcon className="size-4" aria-hidden="true" />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {toMove.map((r) => (
            <div key={r.role} className="flex flex-wrap items-center gap-3 border-b border-divider bg-active px-5 py-3">
              <label htmlFor={`pr-move-${r.role}`} className="min-w-0 flex-[1_1_240px] text-[13.5px] text-ink">
                {people(r.users)} {r.users === 1 ? 'holds' : 'hold'} <span className="font-mono text-[13px]">{r.role}</span>. Give them this role instead:
              </label>
              <div className="w-[180px]">
                <Select
                  id={`pr-move-${r.role}`}
                  value={moves[r.role] ?? ''}
                  onValueChange={(v) => setMoves({ ...moves, [r.role]: v })}
                  options={[{ value: '', label: 'Choose a role' }, ...roles.map((x) => ({ value: x.role, label: x.role }))]}
                />
              </div>
            </div>
          ))}
          <form onSubmit={add} className="flex flex-wrap items-start gap-2 px-5 py-3">
            <Input
              className="w-[180px] font-mono text-[13px]"
              aria-label="New role"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="new-role"
              autoComplete="off"
              maxLength={32}
            />
            <Button type="submit" variant="secondary" disabled={!name.trim()}>
              Add role
            </Button>
            {nameError ? (
              <p className="m-0 w-full text-[13.5px] text-destructive" role="alert">
                {nameError}
              </p>
            ) : null}
          </form>
          {set.error ? (
            <p className="m-0 border-t border-divider px-5 py-3 text-[13.5px] text-destructive" role="alert">
              {errorMessage(set.error)}
            </p>
          ) : null}
        </>
      )}
    </Card>
  )
}

const WHO = [
  { many: false, title: 'One organization', body: 'A site, a school or a company. Each person has one role in the app.' },
  { many: true, title: 'Many customers', body: 'Each customer is an organization with its own members, and people have a role in each.' },
]

/** Who uses the app: one organization, or many customers. It turns Auth's organizations on or off. */
function WhoUsesIt({ project, settings }: { project: Project; settings: AuthSettings }) {
  const put = usePutAuthSettings(project.slug)
  const choose = (many: boolean) => {
    if (many === settings.orgs.on || put.isPending) return
    void put.mutateAsync({ ...settings, orgs: { ...settings.orgs, on: many } }).then(
      () => toast.success(many ? 'Organizations are on' : 'Organizations are off'),
      (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
    )
  }
  return (
    <Card className="gap-0 overflow-hidden p-0">
      <h2 id="pr-who" className="m-0 border-b border-divider px-5 py-3.5 text-[15px] font-medium text-heading">
        Who uses {project.name}?
      </h2>
      <div role="radiogroup" aria-labelledby="pr-who" className="grid gap-2.5 px-5 py-4 sm:grid-cols-2">
        {WHO.map((w) => {
          const on = settings.orgs.on === w.many
          return (
            <button
              key={w.title}
              type="button"
              role="radio"
              aria-checked={on}
              disabled={put.isPending}
              onClick={() => choose(w.many)}
              className={cn(
                'flex cursor-pointer items-start gap-3 rounded-xl border bg-transparent px-4 py-3.5 text-left',
                on ? 'border-[color-mix(in_oklab,var(--primary)_55%,var(--border))] bg-accent' : 'border-border hover:bg-active',
              )}
            >
              <span
                aria-hidden="true"
                className={cn('mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border', on ? 'border-primary' : 'border-input')}
              >
                {on ? <span className="size-2 rounded-full bg-primary" /> : null}
              </span>
              <span className="flex flex-col gap-0.5">
                <span className="text-[14.5px] font-medium text-heading">{w.title}</span>
                <span className="text-[13.5px] text-muted-foreground">{w.body}</span>
              </span>
            </button>
          )
        })}
      </div>
    </Card>
  )
}

/** Auth › Roles and permissions for an app one organization uses: a role per person, and what each may do in the code. */
export function SingleOrgRoles({ project, settings }: { project: Project; settings: AuthSettings }) {
  const roles = useProjectRoles(project.slug)
  const first = roles.data?.[0]?.role.replaceAll('-', '_') ?? 'admin'
  const second = roles.data?.[1]?.role.replaceAll('-', '_') ?? 'guard'
  return (
    <div className="flex flex-col gap-6">
      <PageHeader title="Roles and permissions" description={`Each person who signs in to ${project.name} has one role. Your code says what each role may do.`} />
      <div className="flex flex-wrap items-start gap-x-10 gap-y-8">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          <WhoUsesIt project={project} settings={settings} />
          <ProjectRolesCard project={project} title="Roles" about="A person's role is in their token. Changing it reaches them with their next one." />
        </div>
        <aside className="flex min-w-0 flex-[1_1_260px] flex-col gap-7 text-[14px] lg:max-w-[320px] lg:border-l lg:border-divider lg:pl-8">
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">What each role may do</h3>
            <pre className="m-0 overflow-auto rounded-lg border border-divider bg-[color-mix(in_oklab,var(--ink)_3%,var(--card))] px-3.5 py-3 font-mono text-[12px] leading-relaxed text-ink">
              {`// permissions.rs
floor::permissions! {
  gates: {
    open: [${first}, ${second}],
  },
  vehicles: {
    write: [${first}],
  },
}`}
            </pre>
            <span className="text-[13px] text-faint">It ships with your backend, so a change is tested and deployed like any other. Nothing here can take a permission away.</span>
          </section>
          <section className="flex flex-col gap-3">
            <h3 className="m-0 text-[12px] font-medium text-faint">Who has which role</h3>
            <Link to={paths.authUsers(project.slug)} className="flex items-center gap-2 text-ink no-underline hover:underline">
              <UsersIcon className="size-4 text-faint" aria-hidden="true" />
              Change it in Users
            </Link>
            <a
              className="flex items-center gap-2 text-ink no-underline hover:underline"
              href="https://usefloor.dev/docs/build/realtime-and-permissions"
              target="_blank"
              rel="noreferrer"
            >
              <BookOpenIcon className="size-4 text-faint" aria-hidden="true" />
              Permissions in the docs
            </a>
          </section>
        </aside>
      </div>
    </div>
  )
}
