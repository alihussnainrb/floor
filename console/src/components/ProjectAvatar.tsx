import { cn } from '@/lib/utils'

// Fixed colours for the known products (from the design); others get a stable pick.
const known: Record<string, string> = {
  sac: '#6941C6',
  stc: '#C4320A',
  sl: '#1570EF',
  maps: '#0B7C94',
}
const palette = ['#6941C6', '#C4320A', '#1570EF', '#0B7C94', '#067647', '#B54708', '#175CD3']

export function projectColor(slug: string) {
  if (known[slug]) return known[slug]
  let h = 0
  for (const c of slug) h = (h * 31 + c.charCodeAt(0)) >>> 0
  return palette[h % palette.length]
}

const sizes = {
  sm: 'size-[22px] rounded-[6px] text-[10px]',
  md: 'size-[34px] rounded-md text-xs',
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
