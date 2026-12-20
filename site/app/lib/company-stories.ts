// Use each team's wordmark in the selector and its symbol in the animated illustration.
// A profile can be listed before the team supplies an approved quote.
export type CompanyStory = {
  company: string;
  domain: string;
  wordmark: string;
  logo: string;
  headline: string;
  description: string;
  review?: { quote: string; role: string; author?: string };
};

export const companyStories: CompanyStory[] = [
  {
    company: 'InLights',
    domain: 'inlights.ai',
    wordmark: '/stories/inlights.webp',
    logo: '/stories/inlights-mark.svg',
    headline: 'Adaptive traffic signals',
    description:
      'InLights uses live traffic data to coordinate signal timing across intersections as queues build and clear.',
  },
  {
    company: 'Yarrel',
    domain: 'yarrel.com',
    wordmark: '/stories/yarrel.svg',
    logo: '/stories/yarrel-mark.svg',
    headline: 'Fleet safety',
    description:
      'Yarrel’s cameras warn truck drivers when they get drowsy or distracted. Fleet managers can review each alert with a video clip and location.',
  },
];
