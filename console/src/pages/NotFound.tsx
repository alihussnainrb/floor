import { Link } from 'react-router'

import { Button } from '@/components/ui/button'

export function NotFound() {
  return (
    <div className="flex flex-col items-start gap-3">
      <h1 className="m-0 text-[28px] font-extrabold">Page not found</h1>
      <p className="m-0 text-subtle">There's nothing at this address in the Floor console.</p>
      <Button variant="secondary" asChild>
        <Link to="/">Go to Overview</Link>
      </Button>
    </div>
  )
}
