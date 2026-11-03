import type * as React from 'react'

import { cn } from '@/lib/utils'

function Table({ className, ...props }: React.ComponentProps<'table'>) {
  return (
    <div className="overflow-x-auto">
      <table className={cn('w-full border-collapse', className)} {...props} />
    </div>
  )
}

function TableHeader({ className, ...props }: React.ComponentProps<'thead'>) {
  return <thead className={cn('bg-background text-[13px] text-subtle', className)} {...props} />
}

function TableBody(props: React.ComponentProps<'tbody'>) {
  return <tbody {...props} />
}

function TableRow({ className, ...props }: React.ComponentProps<'tr'>) {
  return <tr className={cn('border-t border-divider first:border-t-0', className)} {...props} />
}

function TableHead({ className, ...props }: React.ComponentProps<'th'>) {
  return (
    <th
      scope="col"
      className={cn('px-3 py-3 text-left font-semibold first:pl-5 last:pr-5', className)}
      {...props}
    />
  )
}

function TableCell({ className, ...props }: React.ComponentProps<'td'>) {
  return <td className={cn('px-3 py-3.5 first:pl-5 last:pr-5', className)} {...props} />
}

export { Table, TableBody, TableCell, TableHead, TableHeader, TableRow }
