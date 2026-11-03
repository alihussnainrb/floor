import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router'

import { CreateProjectDialog } from '@/components/CreateProjectDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { ProjectAvatar } from '@/components/ProjectAvatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { errorMessage } from '@/lib/api'
import { useProjects } from '@/lib/queries'
import { formatDate } from '@/lib/utils'

export function ProjectsList() {
  const projects = useProjects()
  const [query, setQuery] = useState('')
  const [creating, setCreating] = useState(false)

  const q = query.trim().toLowerCase()
  const rows = (projects.data ?? []).filter(
    (p) =>
      !q ||
      p.name.toLowerCase().includes(q) ||
      p.slug.includes(q) ||
      p.hostnames.some((h) => h.includes(q)),
  )

  return (
    <>
      <PageHeader
        title="Projects"
        description="Each InLights product on Floor is a project with its own hostnames, MQTT prefix, storage prefix and secrets."
        actions={
          <Button onClick={() => setCreating(true)}>
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            New project
          </Button>
        }
      />

      <div className="flex flex-wrap gap-2.5">
        <label htmlFor="pl-search" className="sr-only">
          Search projects
        </label>
        <Input
          id="pl-search"
          type="search"
          placeholder="Search by name, slug or hostname"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="max-w-[380px] flex-[1_1_280px]"
        />
      </div>

      <Card aria-label="Projects" className="overflow-hidden">
        {projects.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(projects.error)}</p>
        ) : projects.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading projects…</p>
        ) : rows.length === 0 ? (
          <div className="flex flex-col items-start gap-3 p-5">
            <p className="m-0 text-subtle">
              {q ? `No project matches "${query}".` : 'No projects yet.'}
            </p>
            {!q ? (
              <Button variant="secondary" size="sm" onClick={() => setCreating(true)}>
                Create the first project
              </Button>
            ) : null}
          </div>
        ) : (
          <Table className="min-w-[720px]">
            <TableHeader>
              <tr>
                <TableHead>Project</TableHead>
                <TableHead>Hostnames</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Updated</TableHead>
                <TableHead>Created</TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {rows.map((p) => (
                <TableRow key={p.id} className="hover:bg-[#FBFCFC]">
                  <TableCell>
                    <div className="flex items-center gap-3">
                      <ProjectAvatar slug={p.slug} />
                      <div>
                        <Link
                          to={`/projects/${p.slug}`}
                          className="font-bold text-heading no-underline hover:text-primary"
                        >
                          {p.name}
                        </Link>
                        <div className="font-mono text-xs text-muted-foreground">{p.slug}</div>
                      </div>
                    </div>
                  </TableCell>
                  <TableCell className="text-[13px]">
                    {p.hostnames.length === 0 ? (
                      <span className="text-muted-foreground">No hostname yet</span>
                    ) : (
                      <>
                        {p.hostnames[0]}
                        {p.hostnames.length > 1 ? (
                          <div className="text-muted-foreground">
                            +{p.hostnames.length - 1} more
                          </div>
                        ) : null}
                      </>
                    )}
                  </TableCell>
                  <TableCell>
                    {p.hostnames.length === 0 ? (
                      <Badge tone="neutral">Setting up</Badge>
                    ) : (
                      <Badge tone="success">Routed</Badge>
                    )}
                  </TableCell>
                  <TableCell className="text-subtle">{formatDate(p.updated_at)}</TableCell>
                  <TableCell className="text-subtle">{formatDate(p.created_at)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <Card aria-labelledby="pl-cli" className="flex-row flex-wrap items-center gap-4 px-5 py-[18px]">
        <div className="flex-[1_1_300px]">
          <h2 id="pl-cli" className="m-0 text-base font-bold">
            Prefer the terminal?
          </h2>
          <p className="m-0 mt-0.5 text-subtle">
            Every action here has a <span className="font-mono">floor</span> CLI command, so projects
            can be created from CI.
          </p>
        </div>
        <code className="flex-[1_1_420px] rounded-md bg-ink px-3.5 py-3 font-mono text-[13px] text-[#E5EAEE]">
          floor projects create parking --name "Smart Parking" --host parking.inlights.ai
        </code>
      </Card>

      <CreateProjectDialog open={creating} onOpenChange={setCreating} />
    </>
  )
}
