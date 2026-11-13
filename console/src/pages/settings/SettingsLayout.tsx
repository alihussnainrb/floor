import { NavLink, Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { cn } from '@/lib/utils'

function Tab({ to, end, label }: { to: string; end?: boolean; label: string }) {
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
    </NavLink>
  )
}

export function SettingsLayout() {
  return (
    <>
      <PageHeader
        title="Settings"
        description="How this Floor installation is set up. Most of it lives in floord.toml and environment variables."
      />
      <nav aria-label="Settings sections" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <Tab to="/settings" end label="Platform & access" />
        <Tab to="/settings/audit" label="Audit log" />
      </nav>
      <Outlet />
    </>
  )
}
