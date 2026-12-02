import { projectColor } from '@/lib/colors'
import { cn } from '@/lib/utils'

export { projectColor } from '@/lib/colors'

const sizes = {
  sm: 'size-[22px] rounded-[6px] text-[11px]',
  md: 'size-[34px] rounded-md text-[13px]',
  lg: 'size-12 rounded-xl text-[15px]',
}

export function ProjectAvatar({ slug, size = 'md' }: { slug: string; size?: keyof typeof sizes }) {
  const label = slug.length > 4 ? slug.slice(0, 4) : slug
  return (
    <span
      aria-hidden="true"
      className={cn(
        'flex shrink-0 items-center justify-center font-mono font-medium text-white',
        sizes[size],
      )}
      style={{ background: projectColor(slug) }}
    >
      {label}
    </span>
  )
}
