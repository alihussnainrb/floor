import { Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'
import { useMapsStatus } from '@/lib/queries'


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
      <SectionTabs
        label="Map sections"
        tabs={[
          { to: '/map', end: true, label: 'Live map' },
          { to: '/map/layers', label: 'Layers' },
          { to: '/map/keys', label: 'Keys & usage' },
          { to: '/map/data', label: 'Map data' },
        ]}
      />
      <Outlet />
    </>
  )
}
