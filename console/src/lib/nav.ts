// The console's navigation (design: "Direction A", in the sidebar of "Sidebar 2"). Floor itself
// and each project have their own groups down the sidebar; a group with more than one page
// opens to list them.

import {
  ActivityIcon,
  ArchiveIcon,
  ClockIcon,
  CodeIcon,
  CpuIcon,
  DatabaseIcon,
  GlobeIcon,
  HouseIcon,
  KeyRoundIcon,
  type LucideIcon,
  MapIcon,
  MessageSquareIcon,
  PackageIcon,
  ScrollTextIcon,
  ServerIcon,
  SlidersHorizontalIcon,
  UsersIcon,
} from 'lucide-react'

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
  icon: LucideIcon
  items: NavItem[]
}

/**
 * The project pages a customer can open: those that read only the project's own API
 * (`/v1/projects/{slug}/…`). Data (it shows Floor's database and cache servers), WhatsApp and
 * email (Floor's numbers and domains), maps and Sign-in and access stay super admins' for now.
 */
const CUSTOMER_PAGES = new Set([
  '',
  '/fleet/devices',
  '/fleet/types',
  '/fleet/telemetry',
  '/fleet/releases',
  '/fleet/provisioning',
  '/fleet/cameras',
  '/code/deploys',
  '/auth',
  '/auth/methods',
  '/auth/signups',
  '/auth/messages',
  '/auth/keys',
  '/messages/templates',
  '/messages/log',
  '/messages/webhooks',
  '/watch',
  '/watch/alerts',
  '/watch/rules',
  '/settings',
  '/settings/environments',
  '/settings/variables',
])

/**
 * `root` is the project an environment belongs to: its Environments page lives there. A
 * customer (`customer`) sees only the pages that work for them.
 */
export function projectGroups(slug: string, root = slug, customer = false): NavGroup[] {
  const all = allProjectGroups(slug, root)
  if (!customer) return all
  const base = paths.project(slug)
  return all
    .map((g) => ({ ...g, items: g.items.filter((it) => CUSTOMER_PAGES.has(it.to.slice(base.length))) }))
    .filter((g) => g.items.length > 0)
}

function allProjectGroups(slug: string, root: string): NavGroup[] {
  return [
    { id: 'home', label: 'Home', icon: HouseIcon, items: [{ label: 'Home', to: paths.project(slug), end: true }] },
    {
      id: 'fleet',
      label: 'Fleet',
      icon: CpuIcon,
      items: [
        { label: 'Devices', to: paths.devices(slug) },
        { label: 'Types', to: paths.types(slug) },
        { label: 'Telemetry', to: paths.telemetry(slug) },
        { label: 'Releases', to: paths.releases(slug) },
        { label: 'Provisioning', to: paths.provisioning(slug) },
        { label: 'Cameras', to: paths.cameras(slug) },
      ],
    },
    {
      id: 'code',
      label: 'Code',
      icon: CodeIcon,
      items: [
        { label: 'Deploys', to: paths.deploys(slug) },
      ],
    },
    {
      id: 'data',
      label: 'Data',
      icon: DatabaseIcon,
      items: [
        { label: 'Database and key-value', to: paths.database(slug), end: true },
        { label: 'Files', to: paths.files(slug) },
        { label: 'Queues and schedules', to: paths.queues(slug) },
      ],
    },
    {
      id: 'auth',
      label: 'Auth',
      icon: KeyRoundIcon,
      items: [
        { label: 'Users', to: paths.authUsers(slug), end: true },
        { label: 'Sign-in methods', to: paths.authMethods(slug) },
        { label: 'Sign-ups and sessions', to: paths.authSignups(slug) },
        { label: 'Messages', to: paths.authMessages(slug) },
        { label: 'Keys and URLs', to: paths.authKeys(slug) },
      ],
    },
    {
      id: 'messages',
      label: 'Messages',
      icon: MessageSquareIcon,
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
      icon: MapIcon,
      items: [
        { label: 'Live map', to: paths.map(slug), end: true },
        { label: 'Layers', to: paths.mapLayers(slug) },
        { label: 'Keys', to: paths.mapKeys(slug) },
      ],
    },
    {
      id: 'watch',
      label: 'Watch',
      icon: ActivityIcon,
      items: [
        { label: 'Logs', to: paths.logs(slug), end: true },
        { label: 'Alerts', to: paths.alerts(slug) },
        { label: 'Rules', to: paths.rules(slug) },
      ],
    },
    {
      id: 'settings',
      label: 'Settings',
      icon: SlidersHorizontalIcon,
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
  { id: 'home', label: 'Home', icon: HouseIcon, items: [{ label: 'Home', to: paths.home, end: true }] },
  { id: 'server', label: 'Server', icon: ServerIcon, items: [{ label: 'Server', to: paths.server }] },
  { id: 'gateway', label: 'Gateway', icon: GlobeIcon, items: [{ label: 'Gateway', to: paths.gateway }] },
  {
    id: 'people',
    label: 'Accounts',
    icon: UsersIcon,
    items: [
      { label: 'Early access', to: paths.earlyAccess },
      { label: 'People', to: paths.people, end: true },
      { label: 'Teams', to: paths.orgs },
    ],
  },
  { id: 'backups', label: 'Backups', icon: ArchiveIcon, items: [{ label: 'Backups', to: paths.backups }] },
  { id: 'jobs', label: 'Jobs', icon: ClockIcon, items: [{ label: 'Jobs', to: paths.jobs }] },
  { id: 'maps', label: 'Maps', icon: MapIcon, items: [{ label: 'Maps', to: paths.maps }] },
  { id: 'packages', label: 'CLI releases', icon: PackageIcon, items: [{ label: 'CLI releases', to: paths.packages }] },
  {
    id: 'watch',
    label: 'Watch',
    icon: ActivityIcon,
    items: [
      { label: 'Logs', to: paths.watch, end: true },
      { label: 'Alerts', to: paths.watchAlerts },
    ],
  },
  { id: 'audit', label: 'Audit log', icon: ScrollTextIcon, items: [{ label: 'Audit log', to: paths.audit }] },
  {
    id: 'settings',
    label: 'Settings',
    icon: SlidersHorizontalIcon,
    items: [
      { label: 'Platform', to: paths.settings, end: true },
      { label: 'Tokens and AI tools', to: paths.tokens },
      { label: 'Sign-in', to: paths.signIn },
    ],
  },
]

/** A customer's console outside a project: their team's projects. Floor itself is its super admins'. */
export const teamGroups: NavGroup[] = [
  { id: 'home', label: 'Projects', icon: HouseIcon, items: [{ label: 'Projects', to: paths.home, end: true }] },
  { id: 'team', label: 'Team', icon: UsersIcon, items: [{ label: 'Team', to: paths.team }] },
]

/** The groups outside a project for this person. */
export function homeGroups(superAdmin: boolean | undefined): NavGroup[] {
  return superAdmin === false ? teamGroups : floorGroups
}

/** Whether `pathname` is this page or below it. */
export function under(pathname: string, item: NavItem) {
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
