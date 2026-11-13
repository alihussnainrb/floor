import { Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { useAlerts } from '@/lib/queries'


export function ObservabilityLayout() {
  const alerts = useAlerts()
  const firing = (alerts.data?.active ?? []).filter((a) => a.state === 'firing').length
  return (
    <>
      <PageHeader
        title="Observability"
        description="Logs, metrics and alerts for floord, the daemons it runs, workers and devices. Logs are kept 14 days, metrics 30."
      />
      <SectionTabs
        label="Observability sections"
        tabs={[
          { to: '/observability', end: true, label: 'Logs' },
          { to: '/observability/metrics', label: 'Metrics' },
          { to: '/observability/alerts', label: 'Alerts', count: firing, countTone: 'danger', countLabel: 'firing' },
        ]}
      />
      <Outlet />
    </>
  )
}
