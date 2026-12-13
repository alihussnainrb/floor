'use client';

import { useState } from 'react';
import { ArrowLeft, ArrowRight, ArrowUpRight, Quote } from 'lucide-react';
import type { CompanyStory } from '@/lib/company-stories';

type Example = { company: string; logo: string; description: string; guide: string };

function Mark({ logo }: { logo: string }) {
  return <i aria-hidden="true" style={{ maskImage: 'url(' + logo + ')' }} />;
}

export function StorySelector({ items }: { items: (CompanyStory | Example)[] }) {
  const [index, setIndex] = useState(0);
  const story = items[index];
  const reviewing = 'quote' in story;
  const noun = reviewing ? 'review' : 'example';

  return (
    <div className="f-stories-body">
      <div
        className="f-company-list"
        role="group"
        aria-label={reviewing ? 'Company reviews' : 'Example projects'}
      >
        {items.map(({ company, logo }, i) => (
          <button type="button" key={company} aria-pressed={index === i} onClick={() => setIndex(i)}>
            <Mark logo={logo} />
            {company}
          </button>
        ))}
      </div>
      <div className="f-story">
        <div className="f-story-copy">
          <div aria-live="polite" aria-atomic="true">
            <div key={index}>
              {reviewing ? (
                <figure>
                  <Quote aria-hidden="true" size={27} fill="currentColor" />
                  <blockquote>{story.quote}</blockquote>
                  <figcaption>
                    {story.author && <strong>{story.author} · </strong>}
                    {story.role} at {story.company}
                  </figcaption>
                </figure>
              ) : (
                <>
                  <h3>{story.company}</h3>
                  <p>{story.description}</p>
                  <a className="f-link" href={story.guide}>
                    Read the guide <ArrowUpRight size={16} />
                  </a>
                </>
              )}
            </div>
          </div>
          {items.length > 1 && (
            <div className="f-story-controls">
              <button
                type="button"
                aria-label={'Previous ' + noun}
                onClick={() => setIndex((index + items.length - 1) % items.length)}
              >
                <ArrowLeft size={17} />
              </button>
              <button
                type="button"
                aria-label={'Next ' + noun}
                onClick={() => setIndex((index + 1) % items.length)}
              >
                <ArrowRight size={17} />
              </button>
            </div>
          )}
        </div>
        <div className="f-story-mark" aria-hidden="true" key={story.company}>
          <span />
          <span />
          <span />
          <Mark logo={story.logo} />
        </div>
      </div>
    </div>
  );
}
