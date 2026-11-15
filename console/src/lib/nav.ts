// The console's navigation (design: "Direction A"). Floor itself and each project have their
// own groups across the top bar; a group with more than one page lists them down the side.

import { paths } from '@/lib/paths'

export interface NavItem {
  label: string
  to: string
  /** Active only on exactly this path (a group's first page, whose path prefixes the rest). */
  end?: boolean
}

export interface NavGroup {
  id: string
  label: string
  items: NavItem[]
}

/** `root` is the project an environment belongs to: its Environments page lives there. */
export function projectGroups(slug: string, root = slug): NavGroup[] {
  return [
    { id: 'home', label: 'Home', items: [{ label: 'Home', to: paths.project(slug), end: true }] },
    {
      id: 'fleet',
      label: 'Fleet',
      items: [
        { label: 'Devices', to: paths.devices(slug) },
        { label: 'Releases', to: paths.releases(slug) },
        { label: 'Cameras', to: paths.cameras(slug) },
      ],
    },
    {
      id: 'code',
      label: 'Code',
      items: [
        { label: 'Deploys', to: paths.deploys(slug) },
        { label: 'Workers', to: paths.workers(slug) },
      ],
    },
    {
      id: 'data',
      label: 'Data',
      items: [
        { label: 'Database and key-value', to: paths.database(slug), end: true },
        { label: 'Files', to: paths.files(slug) },
        { label: 'Queues and schedules', to: paths.queues(slug) },
      ],
    },
    {
      id: 'messages',
      label: 'Messages',
      items: [
        { label: 'WhatsApp', to: paths.whatsapp(slug), end: true },
        { label: 'Templates', to: paths.templates(slug) },
        { label: 'Message log', to: paths.messageLog(slug) },
        { label: 'Email', to: paths.email(slug) },
        { label: 'Webhooks', to: paths.webhooks(slug) },
      ],
    },
    {
      id: 'map',
      label: 'Map',
      items: [
        { label: 'Live map', to: paths.map(slug), end: true },
        { label: 'Layers', to: paths.mapLayers(slug) },
        { label: 'Keys', to: paths.mapKeys(slug) },
      ],
    },
    {
      id: 'watch',
      label: 'Watch',
      items: [
        { label: 'Logs', to: paths.logs(slug), end: true },
        { label: 'Alerts', to: paths.alerts(slug) },
      ],
    },
    {
      id: 'settings',
      label: 'Settings',
      items: [
        { label: 'General', to: paths.projectSettings(slug), end: true },
        { label: 'Environments', to: paths.environments(root) },
        { label: 'Variables and secrets', to: paths.variables(slug) },
        { label: 'Sign-in and access', to: paths.access(slug) },
      ],
    },
  ]
}

export const floorGroups: NavGroup[] = [
  { id: 'home', label: 'Home', items: [{ label: 'Home', to: paths.home, end: true }] },
  { id: 'server', label: 'Server', items: [{ label: 'Server', to: paths.server }] },
  { id: 'gateway', label: 'Gateway', items: [{ label: 'Gateway', to: paths.gateway }] },
  {
    id: 'people',
    label: 'People',
    items: [
      { label: 'People', to: paths.people, end: true },
      { label: 'Organizations', to: paths.orgs },
    ],
  },
  { id: 'backups', label: 'Backups', items: [{ label: 'Backups', to: paths.backups }] },
  { id: 'jobs', label: 'Jobs', items: [{ label: 'Jobs', to: paths.jobs }] },
  { id: 'maps', label: 'Maps', items: [{ label: 'Maps', to: paths.maps }] },
  {
    id: 'watch',
    label: 'Watch',
    items: [
      { label: 'Logs', to: paths.watch, end: true },
      { label: 'Alerts', to: paths.watchAlerts },
    ],
  },
  { id: 'audit', label: 'Audit log', items: [{ label: 'Audit log', to: paths.audit }] },
  {
    id: 'settings',
    label: 'Settings',
    items: [
      { label: 'Platform', to: paths.settings, end: true },
      { label: 'Tokens and AI tools', to: paths.tokens },
    ],
  },
]

function under(pathname: string, item: NavItem) {
  if (item.end) return pathname === item.to
  return pathname === item.to || pathname.startsWith(`${item.to}/`)
}

/**
 * The group this page belongs to: the one with the longest matching page path, so
 * /p/sac/data/files picks Data's "Files" over Data's first page. A person's page
 * (/people/<id>) falls under People.
 */
export function activeGroup(groups: NavGroup[], pathname: string): NavGroup | undefined {
  let best: { g: NavGroup; len: number } | undefined
  for (const g of groups) {
    for (const it of g.items) {
      const len = under(pathname, { ...it, end: false }) ? it.to.length : -1
      if (len > (best?.len ?? -1) && (it.to !== '/' || pathname === '/')) best = { g, len }
    }
  }
  return best?.g
}
