import { Link } from 'react-router'

import { Button } from '@/components/ui/button'
import { usePaneCrumb } from '@/lib/crumb'

export function NotFound() {
  usePaneCrumb('Not found')
  return (
    <div className="flex flex-col items-start gap-3">
      <h1 className="m-0 text-[28px] font-medium">Page not found</h1>
      <p className="m-0 text-subtle">There's nothing at this address in the Floor console.</p>
      <Button variant="secondary" asChild>
        <Link to="/">Go to Floor</Link>
      </Button>
    </div>
  )
}
