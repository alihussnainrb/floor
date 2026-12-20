import './stories.css';
import { companyStories } from '@/lib/company-stories';
import { StorySelector } from './story-selector';
import { TeamListing } from './team-listing';

export function CompanyStories() {
  return (
    <section className="f-wrap f-section f-stories" id="stories" aria-labelledby="stories-title">
      <div className="f-story-title">
        <h2 className="f-h2" id="stories-title">
          Teams using <em>Floor.</em>
        </h2>
        <TeamListing />
      </div>
      <StorySelector items={companyStories} />
    </section>
  );
}
