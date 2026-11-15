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

/**
 * The project itself, once the project list has loaded. For an environment (`sac-staging`),
 * `root` is the project it belongs to (`sac`) and `environments` lists them all, production
 * first.
 */
export function useScopedProject() {
  const slug = useProjectSlug()
  const projects = useProjects()
  const list = projects.data ?? []
  const project = slug ? list.find((p) => p.slug === slug) : undefined
  const root = project?.parent ? list.find((p) => p.slug === project.parent) : project
  const environments = root ? [root, ...list.filter((p) => p.parent === root.slug)] : []
  return {
    slug,
    project,
    root,
    environments,
    loading: projects.isPending,
    missing: !!slug && projects.isSuccess && !project,
  }
}
