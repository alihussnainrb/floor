import { projectColor } from '@/components/ProjectAvatar'

/** `stc operator`, with the project slug in its colour (as in the design). */
export function RoleChip({ project, role }: { project: string; role: string }) {
  return (
    <span className="mr-1 mb-1 inline-block rounded-sm bg-muted px-2 py-0.5 text-[14px] whitespace-nowrap">
      <span className="font-mono" style={{ color: projectColor(project) }}>
        {project}
      </span>{' '}
      {role}
    </span>
  )
}

export function OperatorChip() {
  return (
    <span className="mr-1 mb-1 inline-block rounded-sm bg-accent px-2 py-0.5 text-[14px] font-medium whitespace-nowrap text-accent-foreground">
      Platform operator
    </span>
  )
}
