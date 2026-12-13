// Add approved reviews here. Use a transparent logo mark from public/ for each company.
export type CompanyStory = {
  company: string;
  logo: string;
  quote: string;
  role: string;
  author?: string;
};

export const companyStories: CompanyStory[] = [];

// These examples double as product use cases when no customer reviews are published.
// The fictional names, attributions and quotes are confined to development and previews.
export const examples = [
  {
    company: 'Relaybox',
    logo: '/stories/relay.svg',
    quote:
      'When we rename a field in Rust, TypeScript points to every screen that needs to change. That made it much easier to keep our issue tracker in sync.',
    role: 'Frontend engineer',
    project: 'Issue tracker',
    description:
      'Build a project board with a Rust API and a typed TypeScript client. When the API changes, the compiler points to the screens you need to update.',
    guide: '/docs/build/dashboard-client',
  },
  {
    company: 'Tracebeam',
    logo: '/stories/trace.svg',
    quote:
      'We tested the dashboard against simulated sensors while the first boards were still at the factory. We could even test what happens when one stops answering.',
    role: 'Firmware lead',
    project: 'Sensor fleet',
    description:
      'Connect a fleet of sensors over MQTT. Test the dashboard with a simulated device, inspect its readings and try sending a new configuration.',
    guide: '/docs/services/devices-and-mqtt',
  },
  {
    company: 'Folioform',
    logo: '/stories/folio.svg',
    quote:
      'A receipt lands in the inbox and the reviewer sees a draft expense beside it. We could build the review flow and the image extraction in the same backend.',
    role: 'Product engineer',
    project: 'AI inbox',
    description:
      'Turn a photo of a receipt into a draft expense. Extract the text, store the result in Postgres and let a reviewer correct it before approval.',
    guide: '/docs/services/ai',
  },
  {
    company: 'Axisnote',
    logo: '/stories/axis.svg',
    quote:
      'Our API and dashboard ship from the same commit. When a release fails, I can see the migration and health check in the same deploy log.',
    role: 'Platform engineer',
    project: 'Analytics',
    description:
      'Serve an analytics dashboard and its API on the same hostname. Package both in one release and check the deployment log as each target goes live.',
    guide: '/docs/ship/deploy',
  },
];
