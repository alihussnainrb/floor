import { siGithub } from 'simple-icons'

import { cn } from '@/lib/utils'

/** GitHub's mark (Simple Icons, CC0): near black, so it takes the heading colour in dark mode. */
export function GithubMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" className={cn('size-4 shrink-0 fill-heading', className)}>
      <path d={siGithub.path} />
    </svg>
  )
}
