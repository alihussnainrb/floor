import type { IconName } from './icons';

export interface Product {
  icon: IconName;
  name: string;
  desc: string;
  /** Its docs page, or the part of the landing page about it. */
  href: string;
}

// The sixteen things every project gets, as the design groups them.
export const GROUPS: { name: string; products: Product[] }[] = [
  {
    name: 'Devices',
    products: [
      { icon: 'devices', name: 'Devices', desc: 'Twins, commands and groups', href: '/docs/services/devices-and-mqtt' },
      { icon: 'types', name: 'Device types', desc: 'Readings, settings and commands', href: '#how' },
      { icon: 'telemetry', name: 'Telemetry', desc: 'Readings and trends by location', href: '#how' },
      { icon: 'rules', name: 'Rules', desc: 'Act per device as readings arrive', href: '#safe' },
      { icon: 'shield', name: 'Provisioning', desc: 'Claim codes and approvals', href: '#devices' },
      { icon: 'release', name: 'Firmware releases', desc: 'Staged updates with failure limits', href: '#safe' },
    ],
  },
  {
    name: 'Backend',
    products: [
      { icon: 'db', name: 'Database', desc: 'A Postgres database per project', href: '/docs/build/database' },
      { icon: 'lock', name: 'Auth', desc: 'Passkeys, email links and GitHub', href: '/docs/services/sign-in' },
      { icon: 'radio', name: 'Realtime', desc: 'Live state over one socket', href: '/docs/build/realtime-and-permissions' },
      { icon: 'code', name: 'Backends', desc: 'Rust services built from GitHub', href: '/docs/start/what-floor-is' },
      { icon: 'clock', name: 'Jobs and cron', desc: 'Queues, schedules and retries', href: '/docs/build/triggers' },
      { icon: 'link', name: 'Webhooks', desc: 'Events to your own services', href: 'https://github.com/alihussnainrb/floor/blob/main/docs/webhooks.md' },
      { icon: 'file', name: 'Files', desc: 'Photos, clips and firmware, by signed URL', href: '/docs/services/files' },
    ],
  },
  {
    name: 'Communication',
    products: [
      { icon: 'chat', name: 'Messages', desc: 'Email, SMS and push', href: '/docs/services/messages' },
      { icon: 'video', name: 'Cameras', desc: 'Live streams and recordings', href: 'https://github.com/alihussnainrb/floor/blob/main/docs/media.md' },
      { icon: 'spark', name: 'Assistant', desc: 'Inspect devices and approve actions', href: '#product' },
    ],
  },
];

export const FOR_AI: Product[] = [
  { icon: 'plug', name: 'MCP server', desc: 'Your projects inside your editor', href: '/docs/reference/cli' },
  { icon: 'file', name: 'llms.txt', desc: 'Every docs page, as Markdown', href: '/docs/llms.txt' },
];

export const RUN_IT: Product[] = [
  { icon: 'cloud', name: 'Hosted Floor', desc: 'Request access to hosted Floor', href: '#start' },
  { icon: 'server', name: 'On your own server', desc: 'floord and Postgres, no Docker', href: '/docs/ship/self-host' },
];

export const LEARN: Product[] = [
  { icon: 'rocket', name: 'Quickstart', desc: 'Your first backend, step by step', href: '/docs/start/first-backend' },
  { icon: 'server', name: 'Self-hosting', desc: 'Floor on your own Linux server', href: '/docs/ship/self-host' },
  { icon: 'file', name: 'llms.txt', desc: 'Every page, for your AI tools', href: '/docs/llms.txt' },
];

export const TOOLS: Product[] = [
  { icon: 'terminal', name: 'floor CLI', desc: 'Projects, tokens and deploys', href: '/docs/reference/cli' },
  { icon: 'plug', name: 'MCP server', desc: 'Your projects inside your editor', href: '/docs/reference/cli' },
  { icon: 'package', name: 'Rust framework', desc: 'Backends as plain async functions', href: '/docs/reference/crate' },
  { icon: 'braces', name: 'floor.toml', desc: "A backend's settings, one file", href: '/docs/reference/floor-toml' },
];

export const CHANGES = [
  {
    date: 'Dec 5, 2026',
    title: 'Device types, telemetry and rules',
    text: 'Define what each model reports. Floor checks and stores each reading, then evaluates the rules for that device.',
  },
  {
    date: 'Dec 3, 2026',
    title: 'Sign in with a passkey, an email link or GitHub',
    text: "Choose how you and your customers sign in to Floor and the products you build.",
  },
  {
    date: 'Dec 3, 2026',
    title: 'Console assistant',
    text: 'Ask about a device, a rule or a release. The assistant asks for approval before making changes.',
  },
  {
    date: 'Dec 1, 2026',
    title: 'Telemetry that survives restarts',
    text: 'Floor buffers readings during database outages and writes them when the database is available again.',
  },
];

/** Where people go to start: the early-access form at the bottom of the landing page. */
export const START = '/#start';
/** Floor's own API, which the form posts to when the landing page is served elsewhere (Vercel). */
export const FLOOR_ORIGIN = 'https://app.usefloor.dev';
export const SIGN_IN = '/login';
