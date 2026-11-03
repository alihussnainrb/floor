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

export function DataLayout() {
  return (
    <>
      <PageHeader
        title="Data"
        description="One Postgres 17 server (with TimescaleDB, PostGIS and pgvector) holds a database per project. Each project also gets its own Valkey user for caching, rate limits and pub/sub."
      />
      <nav aria-label="Data sections" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <Tab to="/data" end label="Databases & cache" />
        <Tab to="/data/storage" label="Blob storage, queues & cron" />
      </nav>
      <Outlet />
    </>
  )
}
