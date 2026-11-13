import { Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'

export function SettingsLayout() {
  return (
    <>
      <PageHeader
        title="Settings"
        description="How this Floor installation is set up. Most of it lives in floord.toml and environment variables."
      />
      <SectionTabs
        label="Settings sections"
        tabs={[
          { to: '/settings', end: true, label: 'Platform' },
          { to: '/settings/tokens', label: 'Access tokens & AI tools' },
          { to: '/settings/audit', label: 'Audit log' },
        ]}
      />
      <Outlet />
    </>
  )
}
