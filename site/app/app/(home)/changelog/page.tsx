import { CHANGES, REPO } from '@/components/landing/data';
import { ArrowUpRight } from 'lucide-react';
import { pageMeta } from '@/lib/seo';

const title = 'Changelog · Floor';
const description = 'Follow new releases and improvements to Floor.';

export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/changelog' }),
};

export default function Page() {
  return (
    <main id="main" className="f-inner">
      <div className="f-history">
        <h1 className="f-h2">
          What’s <em>new.</em>
        </h1>
        <a className="f-link" href={REPO + '/releases'}>
          Releases on GitHub <ArrowUpRight size={15} />
        </a>
        <div className="f-records">
          {CHANGES.map(({ title, text, date }) => (
            <article key={title}>
              <span>{date}</span>
              <div>
                <h2>{title}</h2>
                <p>{text}</p>
              </div>
            </article>
          ))}
        </div>
      </div>
    </main>
  );
}
