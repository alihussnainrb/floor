import { NavLink, Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { useMapsStatus } from '@/lib/queries'
import { cn } from '@/lib/utils'

function Tab({ to, end, children }: { to: string; end?: boolean; children: React.ReactNode }) {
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
      {children}
    </NavLink>
  )
}

export function MapLayout() {
  const status = useMapsStatus()
  const host = status.data?.hostnames[0]
  return (
    <>
      <PageHeader
        title="Map"
        description={
          <>
            Inlights Maps{host ? (
              <>
                {' '}
                at <span className="font-mono text-heading">{host}</span>
              </>
            ) : null}
            : every product's things on one basemap, live as they change.
          </>
        }
      />
      <nav aria-label="Map sections" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <Tab to="/map" end>
          Live map
        </Tab>
        <Tab to="/map/layers">Layers</Tab>
        <Tab to="/map/keys">Keys &amp; usage</Tab>
        <Tab to="/map/data">Map data</Tab>
      </nav>
      <Outlet />
    </>
  )
}
