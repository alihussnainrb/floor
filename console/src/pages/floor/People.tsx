import { PlusIcon } from 'lucide-react'
import { useState } from 'react'

import { InviteDialog } from '@/components/identity/InviteDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { UsersTab } from '@/pages/identity/UsersTab'

export function People() {
  const [inviting, setInviting] = useState(false)
  return (
    <>
      <PageHeader
        title="People"
        description="Everyone with a Floor account, super admins and customers, and what they can open."
        actions={
          <Button onClick={() => setInviting(true)}>
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            Invite someone
          </Button>
        }
      />
      <UsersTab onInvite={() => setInviting(true)} />
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}
