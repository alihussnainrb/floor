// Where every console page lives. A project's pages sit under /p/<slug>; Floor's own pages
// sit at the top. Pages link with these instead of writing paths out.

const p = (slug: string) => `/p/${encodeURIComponent(slug)}`
const e = encodeURIComponent

export const paths = {
  // Floor itself
  home: '/',
  newProject: '/new',
  server: '/server',
  gateway: '/gateway',
  people: '/people',
  orgs: '/people/orgs',
  earlyAccess: '/people/early-access',
  onboard: '/onboard',
  /** A customer's own team. */
  team: '/team',
  /** Approving a `floor login`. */
  cli: '/cli',
  person: (id: string) => `/people/${e(id)}`,
  backups: '/backups',
  jobs: '/jobs',
  maps: '/maps',
  // A program's page sits under /packages/view: /packages/binaries/… are the downloads
  // themselves, served by floord.
  packages: '/packages',
  package: (registry: string, name: string) => `/packages/view/${e(registry)}/${e(name)}`,
  watch: '/watch',
  watchAlerts: '/watch/alerts',
  audit: '/audit',
  settings: '/settings',
  tokens: '/settings/tokens',
  signIn: '/settings/sign-in',

  // A project
  project: (slug: string) => p(slug),
  devices: (slug: string) => `${p(slug)}/fleet/devices`,
  device: (slug: string, id: string) => `${p(slug)}/fleet/devices/${e(id)}`,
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
  database: (slug: string) => `${p(slug)}/data`,
  files: (slug: string) => `${p(slug)}/data/files`,
  queues: (slug: string) => `${p(slug)}/data/queues`,
  authUsers: (slug: string) => `${p(slug)}/auth`,
  authMethods: (slug: string) => `${p(slug)}/auth/methods`,
  authSignups: (slug: string) => `${p(slug)}/auth/signups`,
  authMessages: (slug: string) => `${p(slug)}/auth/messages`,
  authKeys: (slug: string) => `${p(slug)}/auth/keys`,
  providers: (slug: string) => `${p(slug)}/messages`,
  providerNew: (slug: string, channel?: string) => `${p(slug)}/messages/providers/new${channel ? `?channel=${e(channel)}` : ''}`,
  providerAdd: (slug: string, kind: string) => `${p(slug)}/messages/providers/new/${e(kind)}`,
  provider: (slug: string, id: string) => `${p(slug)}/messages/providers/${e(id)}`,
  templates: (slug: string) => `${p(slug)}/messages/templates`,
  messageLog: (slug: string) => `${p(slug)}/messages/log`,
  email: (slug: string) => `${p(slug)}/messages/email`,
  webhooks: (slug: string) => `${p(slug)}/messages/webhooks`,
  deliveries: (slug: string) => `${p(slug)}/messages/webhooks/deliveries`,
  map: (slug: string) => `${p(slug)}/map`,
  mapLayers: (slug: string) => `${p(slug)}/map/layers`,
  mapKeys: (slug: string) => `${p(slug)}/map/keys`,
  logs: (slug: string) => `${p(slug)}/watch`,
  alerts: (slug: string) => `${p(slug)}/watch/alerts`,
  projectSettings: (slug: string) => `${p(slug)}/settings`,
  variables: (slug: string) => `${p(slug)}/settings/variables`,
  environments: (slug: string) => `${p(slug)}/settings/environments`,
  access: (slug: string) => `${p(slug)}/settings/access`,
}
