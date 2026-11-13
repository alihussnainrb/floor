import { Outlet } from 'react-router'

import { PageHeader } from '@/components/layout/PageHeader'
import { SectionTabs } from '@/components/layout/SectionTabs'


export function DataLayout() {
  return (
    <>
      <PageHeader
        title="Data"
        description="One Postgres 17 server (with TimescaleDB, PostGIS and pgvector) holds a database per project. KV is durable in Postgres; each project's Valkey user is its cache. Files go to S3-compatible storage."
      />
      <SectionTabs
        label="Data sections"
        tabs={[
          { to: '/data', end: true, label: 'Databases & KV' },
          { to: '/data/storage', label: 'Blob storage, queues & cron' },
        ]}
      />
      <Outlet />
    </>
  )
}
