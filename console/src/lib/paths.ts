// Where every console page lives. A project's pages sit under /p/<slug>; Floor's own pages (its
// super admins') sit in the admin panel under /admin, like GitLab's. Pages link with these
// instead of writing paths out.

const p = (slug: string) => `/p/${encodeURIComponent(slug)}`
const e = encodeURIComponent

export const paths = {
  // The console: projects
  home: '/',
  newProject: '/new',
  onboard: '/onboard',
  /** A customer's own team. */
  team: '/team',
  /** The team's usage (everyone) and billing (owners, hosted). */
  usage: '/usage',
  billing: '/billing',
  /** AI tools connected through Floor's MCP server. */
  aiTools: '/ai-tools',
  aiTool: (id: string) => `/ai-tools/${encodeURIComponent(id)}`,
  /** The page an AI tool's sign-in lands on. */
  aiAllow: '/ai/allow',
  /** Approving a `floor login`. */
  cli: '/cli',
  // Your own account: everyone's, not the admin panel's.
  tokens: '/settings/tokens',
  signIn: '/settings/sign-in',

  // The admin panel: Floor itself, for its super admins
  admin: '/admin',
  adminSignIn: '/admin/login',
  adminWelcome: '/admin/welcome',
  superUsers: '/admin/super-users',
  server: '/admin/server',
  adminUsage: '/admin/usage',
  adminBilling: '/admin/billing',
  accessRequest: (id: string) => `/admin/people/early-access/${e(id)}`,
  adminTeam: (slug: string) => `/admin/people/orgs/${e(slug)}`,
  gateway: '/admin/gateway',
  people: '/admin/people',
  orgs: '/admin/people/orgs',
  earlyAccess: '/admin/people/early-access',
  person: (id: string) => `/admin/people/${e(id)}`,
  featureRequests: '/admin/feature-requests',
  rateLimits: '/admin/limits',
  backups: '/admin/backups',
  jobs: '/admin/jobs',
  // floord serves the CLI's downloads at /packages/binaries/…; their page is the panel's.
  packages: '/admin/packages',
  package: (registry: string, name: string) => `/admin/packages/view/${e(registry)}/${e(name)}`,
  watch: '/admin/watch',
  watchAlerts: '/admin/watch/alerts',
  audit: '/admin/audit',
  settings: '/admin/settings',

  // A project
  project: (slug: string) => p(slug),
  devices: (slug: string) => `${p(slug)}/fleet/devices`,
  device: (slug: string, id: string) => `${p(slug)}/fleet/devices/${e(id)}`,
  deviceScreen: (slug: string, id: string) => `${p(slug)}/fleet/devices/${e(id)}/screen`,
  deviceConnect: (slug: string, id: string) => `${p(slug)}/fleet/devices/${e(id)}/connect`,
  map: (slug: string) => `${p(slug)}/fleet/map`,
  releases: (slug: string) => `${p(slug)}/fleet/releases`,
  release: (slug: string, id: string) => `${p(slug)}/fleet/releases/${e(id)}`,
  cameras: (slug: string) => `${p(slug)}/fleet/cameras`,
  types: (slug: string) => `${p(slug)}/fleet/types`,
  type: (slug: string, kind: string) => `${p(slug)}/fleet/types/${e(kind)}`,
  telemetry: (slug: string) => `${p(slug)}/fleet/telemetry`,
  provisioning: (slug: string) => `${p(slug)}/fleet/provisioning`,
  rules: (slug: string) => `${p(slug)}/watch/rules`,
  rule: (slug: string, name: string) => `${p(slug)}/watch/rules/${e(name)}`,
  deploys: (slug: string) => `${p(slug)}/code/deploys`,
  deploy: (slug: string, id: string) => `${p(slug)}/code/deploys/${e(id)}`,
  functions: (slug: string) => `${p(slug)}/code/functions`,
  /** The calls a search finds: a handler's, a device's. */
  functionCalls: (slug: string, q: string) => `${p(slug)}/code/functions?q=${e(q)}`,
  functionCall: (slug: string, id: string) => `${p(slug)}/code/functions/${e(id)}`,
  database: (slug: string) => `${p(slug)}/data`,
  /** The SQL editor, with a table open. */
  sqlTable: (slug: string, table: string) => `${p(slug)}/data/sql?table=${e(table)}`,
  sql: (slug: string) => `${p(slug)}/data/sql`,
  files: (slug: string) => `${p(slug)}/data/files`,
  queues: (slug: string) => `${p(slug)}/data/queues`,
  authUsers: (slug: string) => `${p(slug)}/auth`,
  authMethods: (slug: string) => `${p(slug)}/auth/methods`,
  authSignups: (slug: string) => `${p(slug)}/auth/signups`,
  authMessages: (slug: string) => `${p(slug)}/auth/messages`,
  authKeys: (slug: string) => `${p(slug)}/auth/keys`,
  authOrgs: (slug: string) => `${p(slug)}/auth/orgs`,
  authOrgSettings: (slug: string) => `${p(slug)}/auth/orgs/settings`,
  /** By slug; by id for one whose slug would read as the settings page. */
  authOrg: (slug: string, org: { id: string; slug: string }) =>
    `${p(slug)}/auth/orgs/${e(org.slug === 'settings' ? org.id : org.slug)}`,
  authRoles: (slug: string) => `${p(slug)}/auth/roles`,
  authRole: (slug: string, role: string) => `${p(slug)}/auth/roles/org/${e(role)}`,
  authAppRoles: (slug: string) => `${p(slug)}/auth/roles/app`,
  authPermissions: (slug: string) => `${p(slug)}/auth/roles/permissions`,
  authRoleChanges: (slug: string) => `${p(slug)}/auth/roles/changes`,
  /** Users who have a role: `app` for the project's own, `org` for one in some organization. */
  authUsersWith: (slug: string, kind: 'app' | 'org', role: string) => `${p(slug)}/auth?role=${kind}:${e(role)}`,
  providers: (slug: string) => `${p(slug)}/messages`,
  providerNew: (slug: string, channel?: string) => `${p(slug)}/messages/providers/new${channel ? `?channel=${e(channel)}` : ''}`,
  providerAdd: (slug: string, kind: string) => `${p(slug)}/messages/providers/new/${e(kind)}`,
  provider: (slug: string, id: string) => `${p(slug)}/messages/providers/${e(id)}`,
  templates: (slug: string) => `${p(slug)}/messages/templates`,
  template: (slug: string, name: string) => `${p(slug)}/messages/templates/${encodeURIComponent(name)}`,
  messageLog: (slug: string) => `${p(slug)}/messages/log`,
  email: (slug: string) => `${p(slug)}/messages/email`,
  webhooks: (slug: string) => `${p(slug)}/messages/webhooks`,
  webhook: (slug: string, id: string) => `${p(slug)}/messages/webhooks/${e(id)}`,
  logs: (slug: string) => `${p(slug)}/watch`,
  alerts: (slug: string) => `${p(slug)}/watch/alerts`,
  projectSettings: (slug: string) => `${p(slug)}/settings`,
  variables: (slug: string) => `${p(slug)}/settings/variables`,
  environments: (slug: string) => `${p(slug)}/settings/environments`,
  access: (slug: string) => `${p(slug)}/settings/access`,
}
