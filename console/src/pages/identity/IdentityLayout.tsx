import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { Outlet } from 'react-router'

import { InviteDialog } from '@/components/identity/InviteDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { Button } from '@/components/ui/button'
import { useOrgs, useUsers } from '@/lib/queries'


export function IdentityLayout() {
  const users = useUsers()
  const orgs = useOrgs()
  const [inviting, setInviting] = useState(false)

  return (
    <>
      <PageHeader
        title="Identity"
        description="One InLights account per person. Organizations group customers; roles are granted per project."
        actions={
          <Button onClick={() => setInviting(true)}>
            <PlusIcon className="size-[18px]" aria-hidden="true" />
            Invite user
          </Button>
        }
      />
      <SectionTabs
        label="Identity sections"
        tabs={[
          { to: '/identity', end: true, label: 'Users', count: users.data?.length },
          { to: '/identity/orgs', label: 'Organizations', count: orgs.data?.length },
          { to: '/identity/roles', label: 'Roles' },
        ]}
      />
      <Outlet context={{ openInvite: () => setInviting(true) }} />
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}
