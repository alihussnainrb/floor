import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api, type CreateProject, type UpdateProject } from '@/lib/api'

export const keys = {
  ready: ['ready'] as const,
  projects: ['projects'] as const,
  project: (slug: string) => ['projects', slug] as const,
  secrets: (slug: string) => ['projects', slug, 'secrets'] as const,
}

export function useReady() {
  return useQuery({ queryKey: keys.ready, queryFn: api.ready, refetchInterval: 15_000 })
}

export function useProjects() {
  return useQuery({ queryKey: keys.projects, queryFn: api.listProjects })
}

export function useProject(slug: string) {
  return useQuery({ queryKey: keys.project(slug), queryFn: () => api.getProject(slug) })
}

export function useSecrets(slug: string) {
  return useQuery({ queryKey: keys.secrets(slug), queryFn: () => api.listSecrets(slug) })
}

export function useCreateProject() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: CreateProject) => api.createProject(body),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.projects }),
  })
}

export function useUpdateProject(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (body: UpdateProject) => api.updateProject(slug, body),
    onSuccess: (project) => {
      qc.setQueryData(keys.project(slug), project)
      return qc.invalidateQueries({ queryKey: keys.projects, exact: true })
    },
  })
}

export function useDeleteProject() {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (slug: string) => api.deleteProject(slug),
    onSuccess: (_, slug) => {
      qc.removeQueries({ queryKey: keys.project(slug) })
      return qc.invalidateQueries({ queryKey: keys.projects, exact: true })
    },
  })
}

export function usePutSecret(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: ({ name, value }: { name: string; value: string }) =>
      api.putSecret(slug, name, value),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.secrets(slug) }),
  })
}

export function useDeleteSecret(slug: string) {
  const qc = useQueryClient()
  return useMutation({
    mutationFn: (name: string) => api.deleteSecret(slug, name),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.secrets(slug) }),
  })
}
