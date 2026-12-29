// The console's navigation (design: "Direction A", in the sidebar of "Sidebar 2"). Floor itself
// and each project have their own groups down the sidebar; a group with more than one page
// opens to list them.

import {
  ActivityIcon,
  BotIcon,
  ChartColumnIcon,
  InboxIcon,
  UserIcon,
  ArchiveIcon,
  ClockIcon,
  CodeIcon,
  CpuIcon,
  CreditCardIcon,
  DatabaseIcon,
  GlobeIcon,
  HouseIcon,
  KeyRoundIcon,
  type LucideIcon,
  MessageSquareIcon,
  PackageIcon,
  ScrollTextIcon,
  ServerIcon,
  ShieldIcon,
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
  /** A small heading above this group, starting a section of the sidebar (the admin panel's). */
  section?: string
}

/**
 * The project pages a customer can open: those that read only the project's own API
 * (`/v1/projects/{slug}/…`). Email domains (Floor's relay) are Floor's own team's for now.
 */
const CUSTOMER_PAGES = new Set([
  '',
  '/fleet/devices',
  '/fleet/map',
  '/fleet/types',
  '/fleet/telemetry',
  '/fleet/releases',
  '/fleet/provisioning',
  '/fleet/cameras',
  '/code/deploys',
  '/code/functions',
  '/data',
  '/data/sql',
  '/data/files',
  '/data/queues',
  '/auth',
  '/auth/methods',
  '/auth/signups',
  '/auth/messages',
  '/auth/keys',
  '/auth/orgs',
  '/auth/roles',
  '/messages',
  '/messages/templates',
  '/messages/log',
  '/messages/webhooks',
  '/watch',
  '/watch/alerts',
  '/watch/rules',
  '/settings',
  '/settings/environments',
  '/settings/variables',
  '/settings/access',
])

/**
 * `root` is the project an environment belongs to: its Environments page lives there. A
 * customer (`customer`) sees only the pages that work for them; Floor's own team sees all.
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
        { label: 'Map', to: paths.map(slug) },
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
        { label: 'Functions', to: paths.functions(slug) },
      ],
    },
    {
      id: 'data',
      label: 'Data',
      icon: DatabaseIcon,
      items: [
        { label: 'Database and key-value', to: paths.database(slug), end: true },
        { label: 'SQL editor', to: paths.sql(slug) },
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
        { label: 'Organizations', to: paths.authOrgs(slug) },
        { label: 'Roles and permissions', to: paths.authRoles(slug) },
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
        { label: 'Providers', to: paths.providers(slug), end: true },
        { label: 'Templates', to: paths.templates(slug) },
        { label: 'Message log', to: paths.messageLog(slug) },
        { label: 'Email domains', to: paths.email(slug) },
        { label: 'Webhooks', to: paths.webhooks(slug) },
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

/** The admin panel (/admin): Floor itself, for its super admins. One row per page, in three sections. */
export const floorGroups: NavGroup[] = [
  { id: 'home', label: 'Overview', icon: HouseIcon, items: [{ label: 'Overview', to: paths.admin, end: true }] },
  { id: 'server', label: 'Resources', icon: ServerIcon, items: [{ label: 'Resources', to: paths.server }] },
  { id: 'usage', label: 'Usage', icon: ChartColumnIcon, items: [{ label: 'Usage', to: paths.adminUsage }] },
  { id: 'billing', label: 'Billing', icon: CreditCardIcon, items: [{ label: 'Billing', to: paths.adminBilling }] },
  { id: 'early', section: 'Accounts', label: 'Early access', icon: InboxIcon, items: [{ label: 'Early access', to: paths.earlyAccess }] },
  { id: 'people', label: 'People', icon: UserIcon, items: [{ label: 'People', to: paths.people, end: true }] },
  { id: 'teams', label: 'Teams', icon: UsersIcon, items: [{ label: 'Teams', to: paths.orgs }] },
  { id: 'super-users', label: 'Super users', icon: ShieldIcon, items: [{ label: 'Super users', to: paths.superUsers }] },
  { id: 'gateway', section: 'Floor', label: 'Domains', icon: GlobeIcon, items: [{ label: 'Domains', to: paths.gateway }] },
  { id: 'feedback', label: 'Feedback', icon: MessageSquareIcon, items: [{ label: 'Feedback', to: paths.featureRequests }] },
  { id: 'backups', label: 'Backups', icon: ArchiveIcon, items: [{ label: 'Backups', to: paths.backups }] },
  { id: 'jobs', label: 'Jobs', icon: ClockIcon, items: [{ label: 'Jobs', to: paths.jobs }] },
  { id: 'packages', label: 'CLI releases', icon: PackageIcon, items: [{ label: 'CLI releases', to: paths.packages }] },
  { id: 'watch', label: 'Logs and alerts', icon: ActivityIcon, items: [{ label: 'Logs and alerts', to: paths.watch }] },
  { id: 'audit', label: 'Audit log', icon: ScrollTextIcon, items: [{ label: 'Audit log', to: paths.audit }] },
  { id: 'settings', label: 'Settings', icon: SlidersHorizontalIcon, items: [{ label: 'Settings', to: paths.settings }] },
]

/** A super admin's console outside a project: every project, and the way into the admin panel. */
export const consoleGroups: NavGroup[] = [
  { id: 'home', label: 'Projects', icon: HouseIcon, items: [{ label: 'Projects', to: paths.home, end: true }] },
  { id: 'ai-tools', label: 'AI tools', icon: BotIcon, items: [{ label: 'AI tools', to: paths.aiTools }] },
  { id: 'admin', label: 'Admin', icon: ShieldIcon, items: [{ label: 'Admin', to: paths.admin }] },
]

/** A customer's console outside a project: their team's projects. Floor itself is its super admins'. */
export const teamGroups: NavGroup[] = [
  { id: 'home', label: 'Projects', icon: HouseIcon, items: [{ label: 'Projects', to: paths.home, end: true }] },
  { id: 'usage', label: 'Usage', icon: ChartColumnIcon, items: [{ label: 'Usage', to: paths.usage }] },
  { id: 'billing', label: 'Billing', icon: CreditCardIcon, items: [{ label: 'Billing', to: paths.billing }] },
  { id: 'team', label: 'Team', icon: UsersIcon, items: [{ label: 'Team', to: paths.team }] },
  { id: 'ai-tools', label: 'AI tools', icon: BotIcon, items: [{ label: 'AI tools', to: paths.aiTools }] },
]

/** Whether `pathname` is in the admin panel. */
export function inAdmin(pathname: string) {
  return pathname === paths.admin || pathname.startsWith(`${paths.admin}/`)
}

/** The admin panel's groups. Early access is on Floor's hosted service only. */
export function adminGroups(earlyAccess = false): NavGroup[] {
  if (earlyAccess) return floorGroups
  // Without early access, People starts the Accounts section.
  return floorGroups.filter((g) => g.id !== 'early').map((g) => (g.id === 'people' ? { ...g, section: 'Accounts' } : g))
}

/** The groups outside a project for this person: the admin panel's inside it, else the console's. */
export function homeGroups(superAdmin: boolean | undefined, earlyAccess = false, pathname = '/'): NavGroup[] {
  if (superAdmin === false) return teamGroups
  return inAdmin(pathname) ? adminGroups(earlyAccess) : consoleGroups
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
