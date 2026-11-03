import { PlusIcon } from 'lucide-react'
import { useState } from 'react'
import { NavLink, Outlet } from 'react-router'

import { InviteDialog } from '@/components/identity/InviteDialog'
import { PageHeader } from '@/components/layout/PageHeader'
import { Button } from '@/components/ui/button'
import { useOrgs, useUsers } from '@/lib/queries'
import { cn } from '@/lib/utils'

function Tab({ to, end, label, count }: { to: string; end?: boolean; label: string; count?: number }) {
  return (
    <NavLink
      to={to}
      end={end}
      className={({ isActive }) =>
        cn(
          '-mb-px border-b-2 py-2.5 no-underline',
          isActive
            ? 'border-brand font-bold text-accent-foreground'
            : 'border-transparent font-medium text-subtle hover:text-heading',
        )
      }
    >
      {label}
      {count !== undefined ? <span className="ml-1 font-medium text-subtle">{count}</span> : null}
    </NavLink>
  )
}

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
      <nav
        aria-label="Identity sections"
        className="-mt-1 flex flex-wrap gap-6 border-b border-border"
      >
        <Tab to="/identity" end label="Users" count={users.data?.length} />
        <Tab to="/identity/orgs" label="Organizations" count={orgs.data?.length} />
        <Tab to="/identity/roles" label="Roles" />
      </nav>
      <Outlet context={{ openInvite: () => setInviting(true) }} />
      <InviteDialog open={inviting} onOpenChange={setInviting} />
    </>
  )
}
