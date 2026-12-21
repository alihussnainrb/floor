import { FeatureRequest } from '@/components/landing/feature-request';
import { pageMeta } from '@/lib/seo';

const title = 'Request a feature · Floor';
const description = 'Tell the Floor team what would help you build your product.';

export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/feedback' }),
};

export default function Page() {
  return (
    <main id="main" className="f-inner">
      <FeatureRequest />
    </main>
  );
}
