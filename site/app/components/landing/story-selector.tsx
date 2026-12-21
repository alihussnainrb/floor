'use client';

import { useState } from 'react';
import { ArrowLeft, ArrowRight, ArrowUpRight, Quote } from 'lucide-react';
import type { CompanyStory } from '@/lib/company-stories';

export function StorySelector({ items }: { items: CompanyStory[] }) {
  const [index, setIndex] = useState(0);
  const story = items[index];
  const { review } = story;

  return (
    <div className="f-stories-body">
      <div className="f-company-list" role="group" aria-label="Choose a team">
        {items.map(({ company, wordmark, domain }, i) => (
          <button
            type="button"
            key={domain}
            aria-pressed={index === i}
            aria-controls="team-profile"
            onClick={() => setIndex(i)}
          >
            <span className="sr-only">{company}</span>
            <i aria-hidden="true" style={{ maskImage: 'url(' + wordmark + ')' }} />
          </button>
        ))}
      </div>
      <div className="f-story">
        <div className="f-story-copy">
          <div id="team-profile" aria-live="polite" aria-atomic="true">
            <div key={story.domain}>
              {review ? (
                <figure>
                  <Quote aria-hidden="true" size={27} fill="currentColor" />
                  <blockquote>{review.quote}</blockquote>
                  <figcaption>
                    {review.author && <strong>{review.author} · </strong>}
                    {review.role} at {story.company}
                  </figcaption>
                </figure>
              ) : (
                <>
                  <h3>{story.headline}</h3>
                  <p>{story.description}</p>
                </>
              )}
              <a
                className="f-link"
                href={'https://' + story.domain}
                target="_blank"
                rel="noopener noreferrer"
              >
                {story.domain} <ArrowUpRight size={16} />
              </a>
            </div>
          </div>
          {items.length > 1 && (
            <div className="f-story-controls">
              <button
                type="button"
                aria-label="Previous team"
                onClick={() => setIndex((index + items.length - 1) % items.length)}
              >
                <ArrowLeft size={17} />
              </button>
              <button
                type="button"
                aria-label="Next team"
                onClick={() => setIndex((index + 1) % items.length)}
              >
                <ArrowRight size={17} />
              </button>
            </div>
          )}
        </div>
        <div className="f-story-mark" aria-hidden="true" key={story.domain}>
          <span />
          <span />
          <span />
          <i style={{ maskImage: 'url(' + story.logo + ')' }} />
        </div>
      </div>
    </div>
  );
}
