import { useState } from 'react'

import { ConfirmDialog } from '@/components/ConfirmDialog'
import { NewOrgDialog } from '@/components/identity/NewOrgDialog'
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
import { useDeleteOrg, useOrgs } from '@/lib/queries'
import { formatDate } from '@/lib/utils'

export function OrgsTab() {
  const orgs = useOrgs()
  const del = useDeleteOrg()
  const [creating, setCreating] = useState(false)
  const [deleting, setDeleting] = useState<Org | null>(null)

  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="m-0 max-w-[640px] text-subtle">
          Customers (city authorities, housing societies, companies) and the team that runs Floor. Each user
          belongs to at most one.
        </p>
        <Button variant="secondary" onClick={() => setCreating(true)}>
          New organization
        </Button>
      </div>
      <Card className="overflow-hidden">
        {orgs.error ? (
          <p className="m-0 p-5 text-destructive">{errorMessage(orgs.error)}</p>
        ) : orgs.isPending ? (
          <p className="m-0 p-5 text-muted-foreground">Loading organizations…</p>
        ) : (
          <Table stackBelow={640}>
            <TableHeader>
              <tr>
                <TableHead>Organization</TableHead>
                <TableHead>Users</TableHead>
                <TableHead>Projects</TableHead>
                <TableHead>Created</TableHead>
                <TableHead>
                  <span className="sr-only">Actions</span>
                </TableHead>
              </tr>
            </TableHeader>
            <TableBody>
              {orgs.data.map((o) => (
                <TableRow key={o.slug}>
                  <TableCell>
                    <div className="font-medium text-heading">{o.name}</div>
                    <div className="font-mono text-xs text-muted-foreground">{o.slug}</div>
                  </TableCell>
                  <TableCell>{o.users}</TableCell>
                  <TableCell className="font-mono text-[13px]">
                    {o.projects.length ? o.projects.join(', ') : '—'}
                  </TableCell>
                  <TableCell className="text-subtle">{formatDate(o.created_at)}</TableCell>
                  <TableCell className="text-right">
                    {o.users === 0 && o.slug !== 'inlights' ? (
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
        open={deleting !== null}
        onOpenChange={(o) => !o && setDeleting(null)}
        title={`Delete ${deleting?.name}?`}
        description="The organization has no users, so nothing else changes."
        confirmLabel="Delete organization"
        onConfirm={() => del.mutateAsync(deleting?.slug ?? '')}
      />
    </>
  )
}
