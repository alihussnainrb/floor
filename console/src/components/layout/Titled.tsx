import type * as React from 'react'

import { PageHeader } from '@/components/layout/PageHeader'

/** A page that used to sit under a section's header and tabs: its own title above it. */
export function Titled({
  title,
  description,
  actions,
  children,
}: {
  title: string
  description?: React.ReactNode
  actions?: React.ReactNode
  children: React.ReactNode
}) {
  return (
    <>
      <PageHeader title={title} description={description} actions={actions} />
      {children}
    </>
  )
}
