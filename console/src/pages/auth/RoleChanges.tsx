import { HistoryIcon } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'
import { type AuthRole, type AuthRoleDiff, errorMessage } from '@/lib/api'
import { useAuthRoleChanges, useUndoAuthRoleChange } from '@/lib/queries'
import { formatWhen } from '@/lib/utils'

const people = (n: number) => `${n.toLocaleString('en-GB')} ${n === 1 ? 'person' : 'people'}`

/** What a role gets and loses, and how many people that is. */
function Diff({ name, d, done }: { name: string; d: AuthRoleDiff; done?: boolean }) {
  const keys = (list: string[]) =>
    list.map((p) => (
      <code key={p} className="font-mono text-[13px] text-ink">
        {p}
      </code>
    ))
  return (
    <div className="flex flex-col gap-1 text-[13.5px]">
      <span className="font-medium text-heading">
        {name} <span className="font-normal text-muted-foreground">· {people(d.people)}</span>
      </span>
      {d.lost.length > 0 ? <span className="flex flex-wrap gap-x-2 text-destructive">{done ? 'Lost' : 'Loses'} {keys(d.lost)}</span> : null}
      {d.gained.length > 0 ? <span className="flex flex-wrap gap-x-2 text-muted-foreground">{done ? 'Got' : 'Gets'} {keys(d.gained)}</span> : null}
    </div>
  )
}

/** Who loses what, asked before roles are saved. */
export function ReviewRoles({
  open,
  onOpenChange,
  roles,
  diffs,
  saving,
  onSave,
}: {
  open: boolean
  onOpenChange: (o: boolean) => void
  roles: AuthRole[]
  diffs: AuthRoleDiff[]
  saving: boolean
  onSave: () => void
}) {
  const losing = diffs.filter((d) => d.lost.length > 0).reduce((n, d) => n + d.people, 0)
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{losing > 0 ? `${people(losing)} ${losing === 1 ? 'loses' : 'lose'} a permission` : 'Save these changes?'}</DialogTitle>
          <DialogDescription>This changes what people may do in the running app within a minute, with no deploy. You can undo it afterwards.</DialogDescription>
        </DialogHeader>
        <div className="flex max-h-[45vh] flex-col gap-4 overflow-auto">
          {diffs.map((d) => (
            <Diff key={d.role} d={d} name={roles.find((r) => r.key === d.role)?.name ?? d.role} />
          ))}
        </div>
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button onClick={onSave} disabled={saving}>
            {saving ? 'Saving…' : 'Save changes'}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** The latest changes to what roles may do, each with Undo. Nothing until there is one. */
export function RoleChangesCard({ slug, roles }: { slug: string; roles: AuthRole[] }) {
  const changes = useAuthRoleChanges(slug)
  const undo = useUndoAuthRoleChange(slug)
  const list = (changes.data ?? []).slice(0, 5)
  if (list.length === 0) return null
  return (
    <Card className="gap-0 overflow-hidden p-0">
      <div className="flex flex-col gap-0.5 border-b border-divider px-5 py-3.5">
        <h2 className="m-0 flex items-center gap-2 text-[15px] font-medium text-heading">
          <HistoryIcon className="size-4 text-faint" aria-hidden="true" />
          Recent changes
        </h2>
        <span className="text-[13px] text-muted-foreground">Undo gives back what a change took, and keeps what came after it.</span>
      </div>
      <ul className="m-0 flex list-none flex-col p-0">
        {list.map((c) => {
          const what = c.permission ? `${c.undo_of ? 'Brought back' : 'Deleted'} ${c.permission}` : c.undo_of ? 'Undid a change' : 'Changed roles'
          return (
            <li key={c.id} className="flex flex-wrap items-start gap-x-4 gap-y-2 border-b border-divider px-5 py-3 last:border-b-0">
              <div className="flex min-w-0 flex-[1_1_260px] flex-col gap-2">
                <span className="text-[13px] text-muted-foreground">
                  {what} · {c.actor} · {formatWhen(c.at)}
                </span>
                {c.roles.map((d) => (
                  <Diff key={d.role} d={d} done name={roles.find((r) => r.key === d.role)?.name ?? d.role} />
                ))}
              </div>
              {c.undone ? (
                <Badge>Undone</Badge>
              ) : c.undo_of && c.permission ? null : (
                <Button
                  variant="secondary"
                  size="sm"
                  aria-label={`Undo: ${what}, ${formatWhen(c.at)}`}
                  disabled={undo.isPending}
                  onClick={() =>
                    void undo.mutateAsync(c.id).then(
                      () => toast.success('That change is undone'),
                      (e: unknown) => toast.error('That didn’t work', errorMessage(e)),
                    )
                  }
                >
                  Undo
                </Button>
              )}
            </li>
          )
        })}
      </ul>
    </Card>
  )
}
