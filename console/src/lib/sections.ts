// Console navigation, in the order of the approved sidebar. `phase` marks sections whose
// backend module hasn't shipped yet; they render a "coming in Phase N" page.

export type SectionId =
  | 'overview'
  | 'projects'
  | 'identity'
  | 'devices'
  | 'releases'
  | 'messaging'
  | 'webhooks'
  | 'media'
  | 'data'
  | 'workers'
  | 'observability'
  | 'settings'

export interface Section {
  id: SectionId
  label: string
  path: string
  group: 'top' | 'build' | 'operate'
  /** Icon path (24×24, stroked), from the design's sidebar. */
  icon: string
  phase?: number
  summary?: string
  bullets?: string[]
}

export const sections: Section[] = [
  {
    id: 'overview',
    label: 'Overview',
    path: '/',
    group: 'top',
    icon: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  },
  {
    id: 'projects',
    label: 'Projects',
    path: '/projects',
    group: 'top',
    icon: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
  },
  {
    id: 'identity',
    label: 'Identity',
    path: '/identity',
    group: 'build',
    icon: 'M12 4a4 4 0 1 1 0 8a4 4 0 1 1 0-8zM4 21a8 8 0 0 1 16 0',
    phase: 1,
    summary: 'One InLights account for every product, with roles per organization and project.',
    bullets: [
      'Users, organizations and per-project roles',
      'Hosted sign-in page, branded per product, with SSO across products',
      'Sign-in clients (OIDC) for dashboards, mobile apps and product backends',
      'API keys and service accounts',
    ],
  },
  {
    id: 'devices',
    label: 'Devices',
    path: '/devices',
    group: 'build',
    icon: 'M8 6h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4',
    phase: 1,
    summary: 'Every gateway, Jetson and Pi across all products, onboarded and authenticated by Floor.',
    bullets: [
      'Claim and approval queue for new devices',
      'Device tokens for MQTT and video, so per-product ACL files go away',
      'Desired vs reported config, commands with acknowledgements',
      'Online/offline status and health',
    ],
  },
  {
    id: 'releases',
    label: 'Releases',
    path: '/releases',
    group: 'build',
    icon: 'M12 3v12M7 8l5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4',
    phase: 7,
    summary: 'Signed firmware and edge-model updates, rolled out in stages.',
    bullets: [
      'Firmware for ESP32, RAUC bundles for the Pi, Jetson releases, and edge AI models',
      'Signature check on upload',
      'Rollouts by channel and site, 5% → 25% → 100%, pausing on failures',
    ],
  },
  {
    id: 'messaging',
    label: 'Messaging',
    path: '/messaging',
    group: 'build',
    icon: 'M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z',
    phase: 4,
    summary: 'WhatsApp through OpenWA and email, behind one send API for every product.',
    bullets: [
      'WhatsApp number onboarding by QR or pairing code, warm-up and backup numbers',
      'Message log with delivery status',
      'Templates in English and Urdu',
      'Email sender domains with SPF, DKIM and DMARC',
    ],
  },
  {
    id: 'webhooks',
    label: 'Webhooks',
    path: '/webhooks',
    group: 'build',
    icon: 'M13 2 4 14h7l-1 8 9-12h-7z',
    phase: 4,
    summary: 'Signed events from Floor to each product, with retries and a delivery log.',
    bullets: [
      'Per-project endpoints and event filters',
      'Retries for 24 hours, then dead-lettered',
      'Delivery log with redeliver',
    ],
  },
  {
    id: 'media',
    label: 'Media',
    path: '/media',
    group: 'build',
    icon: 'M4 6h10a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2zM16 10l6-3v10l-6-3',
    phase: 7,
    summary: 'Cameras and live video on the shared MediaMTX.',
    bullets: [
      'Camera paths per project, with viewer tokens',
      'Cameras push only while someone is watching',
      'Snapshots and optional recording to storage',
    ],
  },
  {
    id: 'data',
    label: 'Data',
    path: '/data',
    group: 'build',
    icon: 'M4 5c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3zM4 5v14c0 1.7 3.6 3 8 3s8-1.3 8-3V5M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3',
    phase: 2,
    summary: 'A database per project, plus KV, object storage, queues and cron.',
    bullets: [
      'Postgres database and role per project (Timescale, PostGIS, pgvector)',
      'Backups with point-in-time recovery',
      'KV namespaces, object storage, job queues and cron',
    ],
  },
  {
    id: 'workers',
    label: 'Workers',
    path: '/workers',
    group: 'build',
    icon: 'M8 8l-4 4 4 4M16 8l4 4-4 4M14 4l-4 16',
    phase: 6,
    summary: 'Rust functions deployed with `floor deploy`, run on Wasmtime.',
    bullets: [
      'HTTP, MQTT, cron and queue triggers',
      'Bindings for KV, SQL, storage, messaging and AI',
      'Deploy history and per-worker logs',
    ],
  },
  {
    id: 'observability',
    label: 'Observability',
    path: '/observability',
    group: 'operate',
    icon: 'M3 12h4l3 8 4-16 3 8h4',
    phase: 8,
    summary:
      'Logs and metrics already flow into VictoriaLogs and VictoriaMetrics; use Grafana until these views arrive.',
    bullets: ['Logs explorer', 'Metrics overview', 'Alert rules that notify by WhatsApp and email'],
  },
  {
    id: 'settings',
    label: 'Settings',
    path: '/settings',
    group: 'operate',
    icon: 'M12 9a3 3 0 1 1 0 6a3 3 0 1 1 0-6zM12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1',
    phase: 8,
    summary: 'Platform settings, admin access and the audit log.',
    bullets: ['Platform settings', 'Admin tokens and operators', 'Audit log of every change'],
  },
]
