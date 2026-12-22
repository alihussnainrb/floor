import type * as React from 'react'
import { Link } from 'react-router'

import { TryAgain } from '@/components/layout/LoadError'
import { Button } from '@/components/ui/button'
import { PageSkeleton } from '@/components/ui/skeleton'
import { ApiError, errorMessage } from '@/lib/api'

/**
 * What a detail page shows before it has its thing: loading, or why it can't (not found, or
 * the error), with a way back. Project, device, user, release and deployment pages share it.
 */
export function DetailState({
  crumb,
  error,
  what,
  back,
}: {
  crumb?: React.ReactNode
  error: unknown
  /** "release", "deployment"… */
  what: string
  back: { to: string; label: string }
}) {
  if (!error) {
    return (
      <>
        {crumb}
        <PageSkeleton />
      </>
    )
  }
  const notFound = error instanceof ApiError && error.status === 404
  const title = notFound ? `${what[0].toUpperCase()}${what.slice(1)} not found` : `Couldn't load the ${what}`
  return (
    <>
      {crumb}
      <div className="flex flex-col items-start gap-3">
        <h1 className="m-0 text-[28px] font-medium">{title}</h1>
        <p className="m-0 text-subtle" role={notFound ? undefined : 'alert'}>
          {notFound ? 'It may have been deleted, or the link is wrong.' : errorMessage(error)}
        </p>
        <div className="mt-1 flex flex-wrap gap-2">
          {notFound ? null : <TryAgain />}
          <Button variant="secondary" asChild>
            <Link to={back.to}>{back.label}</Link>
          </Button>
        </div>
      </div>
    </>
  )
}
