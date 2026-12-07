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
      { icon: 'types', name: 'Device types', desc: 'What each model reports and takes', href: '#how' },
      { icon: 'telemetry', name: 'Telemetry', desc: 'Kept, rolled up, asked by place', href: '#how' },
      { icon: 'rules', name: 'Rules', desc: 'Act per device as readings arrive', href: '#safe' },
      { icon: 'shield', name: 'Provisioning', desc: 'Claim codes and approvals', href: '#devices' },
      { icon: 'release', name: 'Firmware releases', desc: 'Waves that stop themselves', href: '#safe' },
    ],
  },
  {
    name: 'Backend',
    products: [
      { icon: 'db', name: 'Database', desc: 'Postgres of its own, per project', href: '/docs/build/database' },
      { icon: 'lock', name: 'Auth', desc: 'Passkeys, email links and GitHub', href: '/docs/services/sign-in' },
      { icon: 'radio', name: 'Realtime', desc: 'Live state over one socket', href: '/docs/build/realtime-and-permissions' },
      { icon: 'code', name: 'Backends', desc: 'Rust services built from GitHub', href: '/docs/start/what-floor-is' },
      { icon: 'clock', name: 'Jobs and cron', desc: 'Queues, schedules and retries', href: '/docs/build/triggers' },
      { icon: 'link', name: 'Webhooks', desc: 'Events to your own services', href: '#build' },
      { icon: 'file', name: 'Files', desc: 'Photos, clips and firmware, by signed URL', href: '/docs/services/files' },
    ],
  },
  {
    name: 'Reach',
    products: [
      { icon: 'chat', name: 'Messages', desc: 'Email, SMS and push', href: '/docs/services/messages' },
      { icon: 'video', name: 'Cameras', desc: 'Streams in, recordings kept', href: '#build' },
      { icon: 'spark', name: 'Assistant', desc: 'Knows your fleet, acts on your yes', href: '#product' },
    ],
  },
];

export const FOR_AI: Product[] = [
  { icon: 'plug', name: 'MCP server', desc: 'Your projects inside your editor', href: '/docs/reference/cli' },
  { icon: 'file', name: 'llms.txt', desc: 'Every docs page, as Markdown', href: '/docs/llms.txt' },
];

export const RUN_IT: Product[] = [
  { icon: 'cloud', name: 'Hosted Floor', desc: 'Start in a minute', href: '#run' },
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
    text: 'Say what each model reports and takes. Floor checks every reading against its type, keeps and rolls it up, and runs rules per device as readings arrive.',
  },
  {
    date: 'Dec 3, 2026',
    title: 'Sign in with a passkey, an email link or GitHub',
    text: "On Floor's own sign-in card, for you and for the people who use your products.",
  },
  {
    date: 'Dec 3, 2026',
    title: 'The assistant, in the console',
    text: 'Ask about a device, a rule or a release. It reads first, and changes things only after your yes.',
  },
  {
    date: 'Dec 1, 2026',
    title: 'Telemetry that survives restarts',
    text: 'Readings are kept across floord restarts and database outages, and written once they can be.',
  },
];

/** Where people go to start: the early-access form at the bottom of the landing page. */
export const START = '/#start';
/** Floor's own API, which the form posts to when the landing page is served elsewhere (Vercel). */
export const FLOOR_ORIGIN = 'https://app.floor.yarrel.com';
export const SIGN_IN = '/login';
