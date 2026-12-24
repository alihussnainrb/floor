import { ArrowUpRightIcon, EyeIcon, FileCodeIcon, GitCommitHorizontalIcon, PlusIcon, TriangleAlertIcon, Undo2Icon } from 'lucide-react'
import type * as React from 'react'
import { useState } from 'react'
import { Link } from 'react-router'

import { GithubMark } from '@/components/brand/GithubMark'
import { RailSection } from '@/components/layout/Rail'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'
import type { AuthRoles, AuthRolesRelease, AuthSettings, Project, UnknownRole } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useAuthRoleChanges, useAuthRoleChangesFromCode, useDeployment, usePutAuthSettings } from '@/lib/queries'
import { cn, plural, whenIn } from '@/lib/utils'

import { actorOf, isSystem, listed, nounOf, releaseName, sourceOf, splitPermission } from './orgs-words'
import { DiffList, FormError, IconChip, NewRoleDialog, RailCode, Steps } from './role-parts'

const Mono = ({ children }: { children: React.ReactNode }) => <code className="font-mono text-[13px]">{children}</code>

/** A quiet card over a page's content: what's so, and what can be done about it. */
export function Callout({
  icon,
  tone,
  title,
  actions,
  children,
}: {
  icon: React.ReactNode
  tone?: 'warning'
  title?: React.ReactNode
  actions?: React.ReactNode
  children: React.ReactNode
}) {
  return (
    <div role={tone ? 'status' : undefined} className="flex items-start gap-3.5 rounded-xl border border-border bg-inner px-4 py-3.5">
      {tone ? (
        <span aria-hidden="true" className="grid size-8 shrink-0 place-items-center rounded-lg bg-warning-bg text-warning [&_svg]:size-4">
          {icon}
        </span>
      ) : (
        <IconChip>{icon}</IconChip>
      )}
      <div className="min-w-0 flex-1 pt-1 [overflow-wrap:anywhere]">
        {title ? <h2 className="m-0 text-[14.5px] font-medium text-heading">{title}</h2> : null}
        <div className={cn('text-[14px] text-foreground', title && 'mt-0.5')}>{children}</div>
        {actions ? <div className="mt-2.5 flex flex-wrap items-center gap-2">{actions}</div> : null}
      </div>
    </div>
  )
}

/** Says beside a list that the code decides it. */
export function FromCodeTag() {
  return (
    <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-border px-2.5 py-0.5 text-[13px] whitespace-nowrap text-muted-foreground">
      <FileCodeIcon className="size-3.5" aria-hidden="true" />
      From code
    </span>
  )
}

export function ReleaseLink({ slug, release }: { slug: string; release: AuthRolesRelease }) {
  return (
    <Link to={paths.deploy(slug, release.deployment)} className="font-mono text-[13px] text-muted-foreground no-underline hover:text-ink">
      {releaseName(release)}
    </Link>
  )
}

/** Nothing when the release didn't come from GitHub. */
export function CommitOnGithub({ repository, commit }: { repository?: string | null; commit?: string }) {
  if (!repository || !commit) return null
  return (
    <Button variant="ghost" size="sm" asChild>
      <a href={`https://github.com/${repository}/commit/${commit}`} target="_blank" rel="noreferrer" className="no-underline">
        <GithubMark className="size-3.5" />
        Open the commit on GitHub
        <ArrowUpRightIcon className="size-3.5" aria-hidden="true" />
      </a>
    </Button>
  )
}

function ReleaseCommit({ slug, release }: { slug: string; release: AuthRolesRelease }) {
  const d = useDeployment(slug, release.deployment)
  return <CommitOnGithub repository={d.data?.repository} commit={d.data?.commit} />
}

/** Over permissions the code decides: which release says them, and that Floor's own are still set here. */
export function SetInCode({ slug, roles, what }: { slug: string; roles: AuthRoles; what: string }) {
  const { code, last, file, decides } = sourceOf(roles)
  if (!code || !last || !decides) return null
  const others = code.releases.filter((r) => r !== last)
  return (
    <>
      <div className="sm:hidden">
        <Callout icon={<FileCodeIcon />}>
          Set in code, by <Mono>{last.target}</Mono> · <ReleaseLink slug={slug} release={last} /> {whenIn(last.at)}. Floor permissions, at the bottom,
          are set here.
        </Callout>
      </div>
      <div className="max-sm:hidden">
        <Callout
          icon={<FileCodeIcon />}
          title="Set in code"
          actions={
            <>
              <Button variant="secondary" size="sm" asChild>
                <Link to={paths.deploy(slug, last.deployment)} className="no-underline">
                  Open the deploy
                </Link>
              </Button>
              <ReleaseCommit slug={slug} release={last} />
            </>
          }
        >
          What {what} may do comes from <Mono>{file}</Mono>, as deployed in <Mono>{last.target}</Mono> <ReleaseLink slug={slug} release={last} />,{' '}
          {whenIn(last.at)}
          {others.map((r) => (
            <span key={r.deployment}>
              , and in <Mono>{r.target}</Mono> <ReleaseLink slug={slug} release={r} />
            </span>
          ))}
          . Change the code and deploy to change it. Floor’s own permissions, at the bottom, are still set here.
        </Callout>
      </div>
    </>
  )
}

/** A role the code names that the project doesn't have: nobody gets anything through it. */
export function UnknownRoleNote({
  role,
  org,
  where = 'here',
  actions,
}: {
  role: UnknownRole
  org: boolean
  where?: string
  actions?: React.ReactNode
}) {
  const mark = org ? 'org:' : ''
  const some = role.permissions.slice(0, 4)
  const more = role.permissions.length - some.length
  return (
    <Callout
      icon={<TriangleAlertIcon />}
      tone="warning"
      title={
        <>
          Your code names <code className="font-mono text-[13.5px]">{mark + role.role}</code>, which isn’t a role {where}
        </>
      }
      actions={actions}
    >
      {some.length > 0 ? (
        <>
          In{' '}
          {some.map((p, i) => (
            <span key={p}>
              {i === 0 ? '' : i === some.length - 1 && !more ? ' and ' : ', '}
              <Mono>{p}</Mono>
            </span>
          ))}
          {more > 0 ? ` and ${more} more` : ''}. Nobody gets {role.permissions.length === 1 ? 'that permission' : 'those permissions'} through it.
        </>
      ) : (
        'Nobody can have it.'
      )}
      {role.meant ? (
        <>
          {' '}
          Did you mean <Mono>{role.meant}</Mono>?
        </>
      ) : null}
    </Callout>
  )
}

/** The organization roles the code gets wrong, each with a way to add it. */
export function UnknownOrgRoles({
  slug,
  settings,
  roles,
  unknown,
  commit,
}: {
  slug: string
  settings: AuthSettings
  roles: AuthRoles
  unknown: UnknownRole[]
  commit: React.ReactNode
}) {
  const [adding, setAdding] = useState<string | null>(null)
  return (
    <>
      {unknown.map((u) => (
        <UnknownRoleNote
          key={u.role}
          role={u}
          org
          actions={
            <>
              <Button variant="secondary" size="sm" onClick={() => setAdding(u.role)}>
                <PlusIcon className="size-3.5" aria-hidden="true" />
                Add {u.role} as a role
              </Button>
              {commit}
            </>
          }
        />
      ))}
      {adding ? (
        <NewRoleDialog
          key={adding}
          slug={slug}
          roles={roles}
          noun={nounOf(settings.orgs).one}
          open
          onOpenChange={() => setAdding(null)}
          start={adding}
        />
      ) : null}
    </>
  )
}

export function UnknownInCode({ slug, settings, roles }: { slug: string; settings: AuthSettings; roles: AuthRoles }) {
  const { code, last, decides } = sourceOf(roles)
  if (!code || !last || !decides || code.unknown.length === 0) return null
  return (
    <div className="flex flex-col gap-3">
      <UnknownOrgRoles slug={slug} settings={settings} roles={roles} unknown={code.unknown} commit={<ReleaseCommit slug={slug} release={last} />} />
    </div>
  )
}

export function Facts({ items }: { items: { label: string; value: React.ReactNode }[] }) {
  return (
    <dl className="m-0 flex flex-col gap-2.5">
      {items.map((f) => (
        <div key={f.label}>
          <dt className="text-[13.5px] text-muted-foreground">{f.label}</dt>
          <dd className="m-0 [overflow-wrap:anywhere] text-heading">{f.value}</dd>
        </div>
      ))}
    </dl>
  )
}

/** In a rail: where organization roles' permissions are set, and the way to change that. */
export function SourceSection({ project, settings, roles }: { project: Project; settings: AuthSettings; roles: AuthRoles }) {
  const slug = project.slug
  const { code, last, decides, file } = sourceOf(roles)
  const change = useAuthRoleChanges(slug).data?.[0]
  const [open, setOpen] = useState(false)
  const note = 'm-0 mt-2.5 text-[13px] text-muted-foreground'
  const floor = { label: 'Floor permissions', value: 'Here, in the console' }
  return (
    <RailSection title="Where permissions are set">
      {decides && last ? (
        <>
          <Facts
            items={[
              {
                label: 'Set in',
                value: (
                  <>
                    Code <span className="text-muted-foreground">· {file}</span>
                  </>
                ),
              },
              {
                label: 'Last set by',
                value: (
                  <>
                    Deploy <ReleaseLink slug={slug} release={last} />, {whenIn(last.at)}
                  </>
                ),
              },
              floor,
            ]}
          />
          <p className={note}>Each production deploy shows what it changes.</p>
        </>
      ) : (
        <>
          <Facts
            items={[
              { label: 'Set in', value: 'The console' },
              ...(code && change ? [{ label: 'Last change', value: `${actorOf(change.actor).name}, ${whenIn(change.at)}` }] : []),
              floor,
            ]}
          />
          <p className={note}>
            {code
              ? 'Saves are reviewed first and kept in Changes, with Undo.'
              : 'To set them in code, name these roles in your permissions file and deploy. Floor shows what would change first, and switches only when you say so.'}
          </p>
        </>
      )}
      {code ? (
        <Button variant="secondary" size="sm" className="mt-2.5 w-full" onClick={() => setOpen(true)}>
          Change
        </Button>
      ) : null}
      {open ? <SourceDialog project={project} settings={settings} roles={roles} onClose={() => setOpen(false)} /> : null}
    </RailSection>
  )
}

function SourceDialog({ project, settings, roles, onClose }: { project: Project; settings: AuthSettings; roles: AuthRoles; onClose: () => void }) {
  const put = usePutAuthSettings(project.slug)
  const { decides, file } = sourceOf(roles)
  const noun = nounOf(settings.orgs)
  const now = decides ? 'code' : 'console'
  const [to, setTo] = useState<'code' | 'console'>(decides ? 'console' : 'code')
  const [comparing, setComparing] = useState(false)
  if (comparing) return <UseCodeDialog slug={project.slug} settings={settings} roles={roles} onClose={onClose} />
  const options = [
    {
      is: 'code' as const,
      title: (
        <>
          In code, in <Mono>{file}</Mono>
        </>
      ),
      about: 'Changes ship with a deploy, tested like the rest of your code.',
      points: [
        { icon: GitCommitHorizontalIcon, text: 'Each deploy shows who gets and loses what' },
        { icon: Undo2Icon, text: 'Undo is a rollback or another deploy' },
      ],
    },
    {
      is: 'console' as const,
      title: 'In the console',
      about: 'Tick permissions here and save, with no deploy.',
      points: [
        { icon: EyeIcon, text: 'Each save shows who loses what before it applies' },
        { icon: Undo2Icon, text: 'Every save is kept in Changes, with Undo' },
      ],
    },
  ]
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent className="max-w-[600px]">
        <DialogHeader>
          <DialogTitle id="rs-title">Where are permissions set?</DialogTitle>
          <DialogDescription>
            For the {plural(roles.roles.length, `${noun.one} role`)} in {project.name}. App-wide roles always come from your code.
          </DialogDescription>
        </DialogHeader>
        <div role="radiogroup" aria-labelledby="rs-title" className="flex flex-col gap-2.5">
          {options.map((o) => {
            const on = to === o.is
            return (
              <label
                key={o.is}
                className={cn(
                  'flex cursor-pointer items-start gap-3 rounded-xl border px-4 py-3.5 has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
                  on ? 'border-[color-mix(in_oklab,var(--primary)_55%,var(--border))] bg-accent' : 'border-border hover:bg-active',
                )}
              >
                <input type="radio" name="rs-where" className="sr-only" checked={on} onChange={() => setTo(o.is)} />
                <span
                  aria-hidden="true"
                  className={cn(
                    'mt-0.5 flex size-[18px] shrink-0 items-center justify-center rounded-full border',
                    on ? 'border-primary' : 'border-input bg-field',
                  )}
                >
                  {on ? <span className="size-2 rounded-full bg-primary" /> : null}
                </span>
                <span className="flex min-w-0 flex-col gap-0.5">
                  <span className="flex flex-wrap items-center gap-2 text-[14.5px] font-medium text-heading">
                    <span>{o.title}</span>
                    {o.is === now ? <Badge>Now</Badge> : null}
                  </span>
                  <span className="text-[13.5px] text-muted-foreground">{o.about}</span>
                  {o.points.map((p) => (
                    <span key={p.text} className="mt-1 flex items-start gap-2 text-[13.5px] text-muted-foreground">
                      <p.icon className="mt-[3px] size-3.5 shrink-0" aria-hidden="true" />
                      {p.text}
                    </span>
                  ))}
                </span>
              </label>
            )
          })}
        </div>
        {decides && to === 'console' ? (
          <section className="rounded-xl bg-active px-4 py-3.5 text-[13.5px]">
            <h3 className="m-0 mb-2.5 text-[13.5px] font-medium text-heading">When you switch to the console</h3>
            <Steps
              items={[
                'Every role keeps exactly what it has now. Nobody gains or loses anything.',
                <>
                  Deploys stop changing {noun.one} roles. While <Mono>{file}</Mono> still names them, each deploy says it left them alone.
                </>,
                'You can come back to code later. Floor then shows what the live code would change before it does.',
              ]}
            />
          </section>
        ) : null}
        <FormError error={put.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          {decides ? (
            <Button
              disabled={to === 'code' || put.isPending}
              onClick={() =>
                void put.mutateAsync({ ...settings, orgs: { ...settings.orgs, permissions_from: 'console' } }).then(
                  () => {
                    toast.success('Permissions are set in the console now', `Nobody’s permissions changed. Deploys leave ${noun.one} roles alone.`)
                    onClose()
                  },
                  () => undefined,
                )
              }
            >
              Set them in the console
            </Button>
          ) : (
            <Button disabled={to === 'console'} onClick={() => setComparing(true)}>
              See what the code changes
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** Back to the code, with what it gives and takes first. */
export function UseCodeDialog({ slug, settings, roles, onClose }: { slug: string; settings: AuthSettings; roles: AuthRoles; onClose: () => void }) {
  const put = usePutAuthSettings(slug)
  const would = useAuthRoleChangesFromCode(slug)
  const { code } = sourceOf(roles)
  const noun = nounOf(settings.orgs)
  const diffs = would.data ?? []
  const places = diffs.reduce((n, d) => n + d.gained.length + d.lost.length, 0)
  const nameOf = (key: string) => roles.roles.find((r) => r.key === key)?.name ?? key
  return (
    <Dialog open onOpenChange={(o) => (o ? null : onClose())}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Set permissions from code?</DialogTitle>
          <DialogDescription>
            The code live now, {listed((code?.releases ?? []).map(releaseName))},{' '}
            {!would.data
              ? 'is compared with the console.'
              : places === 0
                ? 'matches the console. Nobody gets or loses anything.'
                : `differs from the console in ${places === 1 ? 'one place' : `${places} places`}.`}{' '}
            From then on each deploy sets what {noun.one} roles may do.
          </DialogDescription>
        </DialogHeader>
        {diffs.length > 0 ? <DiffList diffs={diffs} nameOf={nameOf} permissions={roles.permissions} checks={roles.checks ?? null} /> : null}
        <FormError error={put.error ?? would.error} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            disabled={!would.data || put.isPending}
            onClick={() =>
              void put.mutateAsync({ ...settings, orgs: { ...settings.orgs, permissions_from: 'code' } }).then(
                () => {
                  toast.success('Permissions come from your code now', 'Running apps have them within a minute.')
                  onClose()
                },
                () => undefined,
              )
            }
          >
            Use the code
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** In a rail: a piece of what the code says about these roles, a misspelt one's first. */
export function CodeSays({ roles, noun }: { roles: AuthRoles; noun: ReturnType<typeof nounOf> }) {
  const { code, last, file } = sourceOf(roles)
  if (!code || !last) return null
  const wrong = (p: string) => code.unknown.some((u) => u.permissions.includes(p))
  const named = (p: string) =>
    [
      ...roles.roles.filter((r) => r.permissions.includes(p)),
      ...code.unknown.filter((u) => u.permissions.includes(p)).map((u) => ({ key: u.role })),
    ].map((r) => `org:${r.key}`)
  // The shortest fit beside the page.
  const some = code.permissions
    .filter((p) => named(p).length > 0)
    .sort((a, b) => Number(wrong(b)) - Number(wrong(a)) || named(a).length - named(b).length || a.length - b.length)
    .slice(0, 2)
    .sort()
  const rest = code.permissions.length > some.length
  const ts = file.endsWith('.ts')
  const q = ts ? "'" : '"'
  const list = (p: string, indent: string) => {
    const all = named(p)
    const shown = all.slice(0, 4).map((r) => `${q}${r}${q}`)
    return `[${shown.join(`,\n${indent}`)}${all.length > shown.length ? `,\n${indent}…` : ''}],`
  }
  const lines = ts
    ? ['export default permissions({', ...some.map((p) => `  '${p}':\n    ${list(p, '     ')}`), ...(rest ? ['  …'] : []), '})']
    : [
        'floor::permissions! {',
        ...[...new Set(some.map((p) => splitPermission(p).feature))].flatMap((f) => [
          `  ${f}: {`,
          ...some.filter((p) => splitPermission(p).feature === f).map((p) => `    ${splitPermission(p).action}: ${list(p, '      ')}`),
          '  },',
        ]),
        ...(rest ? ['  …'] : []),
        '}',
      ]
  return (
    <RailSection title="What the code says">
      <RailCode>{[`// ${file}, in ${last.target}`, ...lines].join('\n')}</RailCode>
      <p className="m-0 mt-2.5 text-[13px] text-muted-foreground">
        The same file as your app-wide roles. <code className="font-mono">org:</code> marks {noun.a} role, so {noun.a}’s admin isn’t your app’s admin.
      </p>
    </RailSection>
  )
}

/** In a rail: what the code gives one role. */
export function CodeGives({ slug, roles, role }: { slug: string; roles: AuthRoles; role: { key: string; name: string; permissions: string[] } }) {
  const { code, last } = sourceOf(roles)
  if (!code || !last) return null
  const has = role.permissions.filter((p) => !isSystem(p))
  const meant = code.unknown.find((u) => u.meant === role.key)
  const missed = meant?.permissions.filter((p) => !has.includes(p)) ?? []
  return (
    <RailSection title="In the code">
      <RailCode>
        {[
          `// "org:${role.key}" gets`,
          ...(has.length ? has.slice(0, 14) : ['nothing']),
          ...(has.length > 14 ? [`… and ${has.length - 14} more`] : []),
        ].join('\n')}
      </RailCode>
      <p className="m-0 mt-2.5 text-[13px] [overflow-wrap:anywhere] text-muted-foreground">
        From <ReleaseLink slug={slug} release={last} />.
        {meant && missed.length > 0 ? (
          <>
            {' '}
            {listed(missed.slice(0, 3))} {missed.length === 1 ? 'names' : 'name'} <code className="font-mono">org:{meant.role}</code>, so {role.name}{' '}
            doesn’t get {missed.length === 1 ? 'it' : 'them'}.
          </>
        ) : null}
      </p>
    </RailSection>
  )
}
