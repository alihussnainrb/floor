import { PageHeader } from '@/components/layout/PageHeader'
import { ServerDatabases } from '@/pages/data/DatabasesTab'

/** Backups of every database on the server, and the databases themselves. */
export function Backups() {
  return (
    <>
      <PageHeader title="Backups" description="Every database on this server, Floor's own and each project's, and how they're backed up." />
      <ServerDatabases />
    </>
  )
}
