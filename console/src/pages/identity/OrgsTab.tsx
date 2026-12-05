import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { NewOrgDialog } from '@/components/identity/NewOrgDialog'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui/table'
import { errorMessage, type Org } from '@/lib/api'
import { useDeleteOrg, useOrgs, useUpdateOrg } from '@/lib/queries'
import { formatDate } from '@/lib/utils'

export function OrgsTab() {
  const orgs = useOrgs()
  const del = useDeleteOrg()
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<Org | null>(null)
  const [suspending, setSuspending] = useState<Org | null>(null)
  const update = useUpdateOrg()

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="m-0 max-w-[640px] text-subtle">
          Customers make their team during onboarding; super admins can make one here too. Each person belongs to
          at most one. Suspending a team locks its people out of the console; its projects keep running.
        </p>
        <Button variant="secondary" onClick={() => setCreating(true)}>
          New team
        </Button>
      </div>
      <Card className="overflow-hidden">
        {orgs.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(orgs.error)}</p>
        ) : orgs.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading teams…</p>
        ) : (
          <Table stackBelow={640}>
            <TableHeader>
              <tr>
                <TableHead>Team</TableHead>
                <TableHead>People</TableHead>
                <TableHead>Projects</TableHead>
                <TableHead>Came from</TableHead>
                <TableHead>Made</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {orgs.data.map((o) => (
                <TableRow key={o.slug}>
                  <TableCell>
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-heading">{o.name}</span>
                      {o.slug === 'floor' ? <Badge tone="brand">Super admins</Badge> : null}
                      {o.status === 'suspended' ? <Badge tone="danger">Suspended</Badge> : null}
                    </div>
                    <div className="font-mono text-xs text-muted-foreground">{o.slug}</div>
                  </TableCell>
                  <TableCell>{o.users}</TableCell>
                  <TableCell className="font-mono text-[13px]">
                    {o.projects.length ? o.projects.join(', ') : '—'}
                  </TableCell>
                  <TableCell className="text-subtle">
                    {o.approved_by ? `Early access, approved by ${o.approved_by}` : o.created_by ? `Made by ${o.created_by}` : '—'}
                  </TableCell>
                  <TableCell className="text-subtle">{formatDate(o.created_at)}</TableCell>
                  <TableCell className="text-right whitespace-nowrap">
                    {o.slug !== 'floor' ? (
                      o.status === 'suspended' ? (
                        <button
                          type="button"
                          disabled={update.isPending}
                          onClick={() => update.mutate({ slug: o.slug, status: 'active' })}
                          aria-label={`Reactivate ${o.name}`}
                          className="cursor-pointer rounded-sm px-2 py-1 text-[14px] font-medium text-primary hover:bg-muted"
                        >
                          Reactivate
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={() => setSuspending(o)}
                          aria-label={`Suspend ${o.name}`}
                          className="cursor-pointer rounded-sm px-2 py-1 text-[14px] font-medium text-destructive hover:bg-destructive-bg"
                        >
                          Suspend
                        </button>
                      )
                    ) : null}
                    {o.users === 0 && o.projects.length === 0 && o.slug !== 'floor' ? (
                      <button
                        type="button"
                        onClick={() => setDeleting(o)}
                        aria-label={`Delete ${o.name}`}
                        className="cursor-pointer rounded-sm px-2 py-1 text-[14px] font-medium text-destructive hover:bg-destructive-bg"
                      >
                        Delete
                      </button>
                    ) : null}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>
      <NewOrgDialog open={creating} onOpenChange={setCreating} />
      <ConfirmDialog
        open={suspending !== null}
        onOpenChange={(o) => !o && setSuspending(null)}
        title={`Suspend ${suspending?.name}?`}
        description="Its people can't use the console until you reactivate it. Its projects, devices and apps keep running."
        confirmLabel="Suspend team"
        onConfirm={() => update.mutateAsync({ slug: suspending?.slug ?? '', status: 'suspended' })}
      />
      <ConfirmDialog
        open={deleting !== null}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting?.name}?`}
        description="The team has no people and no projects, so nothing else changes."
        confirmLabel="Delete team"
        onConfirm={() => del.mutateAsync(deleting?.slug ?? '')}
      />
    </>
  )
}
