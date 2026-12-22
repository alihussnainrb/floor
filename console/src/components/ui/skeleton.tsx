import { cn } from '@/lib/utils'

/** A grey block where something is loading, the size of what's coming. */
function Skeleton({ className }: { className?: string }) {
  return <span aria-hidden="true" className={cn('block animate-pulse rounded-md bg-muted motion-reduce:animate-none', className)} />
}

const widths = ['w-[38%]', 'w-[52%]', 'w-[30%]', 'w-[44%]', 'w-[35%]', 'w-[48%]']

/** A list's rows while it loads: the same height as the rows that replace them, so nothing jumps. */
function SkeletonRows({ rows = 6, label = 'Loading' }: { rows?: number; label?: string }) {
  return (
    <div role="status" data-flush className="flex flex-col">
      <span className="sr-only">{label}</span>
      {Array.from({ length: rows }, (_, i) => (
        <span key={i} aria-hidden="true" className="flex h-[45px] items-center gap-4 border-divider px-4 [&:not(:last-child)]:border-b">
          <Skeleton className="size-2.5 rounded-full" />
          <Skeleton className={cn('h-3', widths[i % widths.length])} />
          <Skeleton className="ml-auto h-3 w-14" />
        </span>
      ))}
    </div>
  )
}

/** A whole page while its data loads: its title, then a card of rows. */
function PageSkeleton() {
  return (
    <div role="status" className="flex flex-col gap-7">
      <span className="sr-only">Loading</span>
      <div aria-hidden="true" className="flex flex-col gap-3">
        <Skeleton className="h-6 w-44" />
        <Skeleton className="h-3.5 w-[min(380px,80%)]" />
      </div>
      <div aria-hidden="true" className="overflow-hidden rounded-xl border border-border bg-card">
        <span className="flex h-12 items-center border-b border-divider px-4">
          <Skeleton className="h-3.5 w-32" />
        </span>
        <SkeletonRows />
      </div>
    </div>
  )
}

export { PageSkeleton, Skeleton, SkeletonRows }
