import { NavLink, Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { useAlerts } from '@/lib/queries'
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

export function ObservabilityLayout() {
  const alerts = useAlerts()
  const firing = (alerts.data?.active ?? []).filter((a) => a.state === 'firing').length
  return (
    <>
      <PageHeader
        title="Observability"
        description="Logs, metrics and alerts for floord, the daemons it runs, workers and devices. Logs are kept 14 days, metrics 30."
      />
      <nav aria-label="Observability sections" className="-mt-1 flex flex-wrap gap-6 border-b border-border">
        <Tab to="/observability" end>
          Logs
        </Tab>
        <Tab to="/observability/metrics">Metrics</Tab>
        <Tab to="/observability/alerts">
          Alerts{' '}
          {firing ? (
            <span className="font-bold text-destructive">
              {firing}
              <span className="sr-only"> firing</span>
            </span>
          ) : null}
        </Tab>
      </nav>
      <Outlet />
    </>
  )
}
