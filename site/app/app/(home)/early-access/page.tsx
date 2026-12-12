import { EarlyAccess } from '@/components/landing/early-access';
import { pageMeta } from '@/lib/seo';

const title = 'Get started · Floor';
const description = 'Request access to hosted Floor for your next project.';

export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/early-access' }),
};

export default function Page() {
  return (
    <main id="main" className="f-inner">
      <EarlyAccess />
    </main>
  );
}
