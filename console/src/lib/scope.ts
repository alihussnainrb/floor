import { useMatch } from 'react-router'

import { useProjects } from '@/lib/queries'

/**
 * The project this page belongs to (under /p/<slug>), or undefined on Floor's own pages. Pages
 * that can list every project's things use it to show this project's only: the picker and the
 * project column go, and the filter is fixed to it.
 */
export function useProjectSlug(): string | undefined {
  return useMatch({ path: '/p/:slug', end: false })?.params.slug
}

/** The project itself, once the project list has loaded. */
export function useScopedProject() {
  const slug = useProjectSlug()
  const projects = useProjects()
  const project = slug ? projects.data?.find((p) => p.slug === slug) : undefined
  return { slug, project, loading: projects.isPending, missing: !!slug && projects.isSuccess && !project }
}
