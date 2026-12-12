import {
  Database,
  KeyRound,
  Radio,
  Sparkles,
  Rocket,
  Cpu,
  FileBox,
  Clock,
  MessagesSquare,
  MapPin,
  Code2,
  Waypoints,
} from 'lucide-react';

export const services = [
  { icon: Database, name: 'Database', href: '/docs/build/database', desc: 'Postgres and migrations' },
  { icon: KeyRound, name: 'Auth', href: '/docs/services/sign-in', desc: 'Passkeys, GitHub and email' },
  {
    icon: Radio,
    name: 'Realtime',
    href: '/docs/build/realtime-and-permissions',
    desc: 'Live, typed channels',
  },
  { icon: Sparkles, name: 'AI', href: '/docs/services/ai', desc: 'Chat models and OCR' },
  { icon: Rocket, name: 'Deploys', href: '/docs/ship/deploy', desc: 'GitHub and CLI releases' },
  { icon: Cpu, name: 'Devices', href: '/docs/services/devices-and-mqtt', desc: 'MQTT and device SDKs' },
] as const;

export const extras = [
  { icon: Code2, name: 'API routes', desc: 'Async Rust handlers', href: '/docs/build/routes' },
  { icon: FileBox, name: 'Files', desc: 'Storage and signed URLs', href: '/docs/services/files' },
  { icon: Clock, name: 'Jobs', desc: 'Queues, retries and cron', href: '/docs/build/triggers' },
  { icon: MessagesSquare, name: 'Messages', desc: 'Email, SMS and push', href: '/docs/services/messages' },
  {
    icon: MapPin,
    name: 'Maps',
    desc: 'Locations and geofences',
    href: '/docs/services/maps-and-geofences',
  },
  { icon: Waypoints, name: 'WebSockets', desc: 'Two-way connections', href: '/docs/build/websockets' },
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
    text: 'Choose how you and your customers sign in to Floor and the products you build.',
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

export const START = '/early-access';
export const REPO = 'https://github.com/alihussnainrb/floor';
export const FLOOR_ORIGIN = 'https://app.usefloor.dev';
export const SIGN_IN = '/login';
