import { PlusIcon } from 'lucide-react'
import { Link } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectDot } from '@/components/layout/ScopeSwitcher'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { errorMessage } from '@/lib/api'
import { paths } from '@/lib/paths'
import { useMe, useProjects } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

/** The console's home: a customer's team's projects, or every project for super admins. */
export function TeamHome() {
  const me = useMe()
  const projects = useProjects()
  const user = me.data?.kind === 'user' ? me.data.user : null
  const all = projects.data ?? []
  const list = all.filter((p) => !p.parent)

  return (
    <>
      <PageHeader
        title={user && !user.operator && user.customer ? (user.org?.name ?? 'Your team') : 'Projects'}
        description="Each product gets a project: its own devices, data, sign-in and deploys."
        actions={
          <Button asChild>
            <Link to={paths.newProject} className="no-underline">
              <PlusIcon className="size-[18px]" aria-hidden="true" />
              New project
            </Link>
          </Button>
        }
      />
      <Card aria-labelledby="th-projects" className="overflow-hidden">
        <h2 id="th-projects" className="m-0 px-5 py-4 text-base font-medium text-heading">
          Projects
        </h2>
        {projects.error ? (
          <p className="m-0 px-5 pb-5 text-destructive">{errorMessage(projects.error)}</p>
        ) : projects.isPending ? (
          <p className="m-0 px-5 pb-5 text-muted-foreground">Loading projects…</p>
        ) : list.length === 0 ? (
          <div className="flex flex-col items-start gap-3 px-5 pb-5">
            <p className="m-0 text-subtle">No projects yet. Make one for your first product.</p>
            <Button variant="secondary" size="sm" asChild>
              <Link to={paths.newProject}>Make the first one</Link>
            </Button>
          </div>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {list.map((p) => (
              <li key={p.id} className="border-t border-divider">
                <Link
                  to={paths.project(p.slug)}
                  className="flex flex-wrap items-center gap-x-[18px] gap-y-2 px-5 py-4 text-foreground no-underline hover:bg-background"
                >
                  <ProjectDot slug={p.slug} color={p.color} size={36} />
                  <span className="flex min-w-0 flex-[2_1_200px] flex-col gap-0.5">
                    <span className="text-[15px] font-medium text-ink">{p.name}</span>
                    <span className="truncate font-mono text-[13px] text-subtle">{p.slug}</span>
                  </span>
                  <span className="text-[14px] text-muted-foreground">Made {formatWhen(p.created_at)}</span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </Card>
    </>
  )
}
