import { FloorLogo } from '@/components/logo';
import { ArrowRight } from 'lucide-react';
import '@/components/landing/landing.css';

export default function NotFound() {
  return (
    <main className="f-lp f-lost">
      <a aria-label="Floor home" href="/">
        <FloorLogo className="f-logo" />
      </a>
      <div className="f-valley" aria-hidden="true" />
      <p className="f-eyebrow">404</p>
      <h1 className="f-h2">
        Off the <em>map.</em>
      </h1>
      <p>We couldn’t find that page.</p>
      <div className="f-buttons">
        <a className="f-btn f-btn-pri" href="/">
          Go home <ArrowRight size={16} />
        </a>
        <a className="f-btn f-btn-sec" href="/docs">
          Browse docs
        </a>
      </div>
    </main>
  );
}
