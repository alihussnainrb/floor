import './stories.css';
import { companyStories, examples } from '@/lib/company-stories';
import { StorySelector } from './story-selector';

export function CompanyStories() {
  const sample =
    !companyStories.length &&
    (process.env.VERCEL_ENV === 'preview' || process.env.NODE_ENV === 'development');
  const reviews = companyStories.length > 0 || sample;
  const items = companyStories.length
    ? companyStories
    : sample
      ? examples
      : examples.map(({ project, logo, description, guide }) => ({
          company: project,
          logo,
          description,
          guide,
        }));

  return (
    <section className="f-wrap f-section f-stories" id="stories" aria-labelledby="stories-title">
      <div className="f-story-title">
        <h2 className="f-h2" id="stories-title">
          {reviews ? (
            <>
              Teams using <em>Floor.</em>
            </>
          ) : (
            <>
              What you can <em>build.</em>
            </>
          )}
        </h2>
        {sample && <span>Preview only · Fictional companies and reviews</span>}
      </div>
      <StorySelector items={items} />
    </section>
  );
}
