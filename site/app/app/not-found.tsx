import { FloorLogo } from '@/components/logo';
import { ArrowRight } from 'lucide-react';
import '@/components/landing/landing.css';

export default function NotFound() {
  return (
    <main className="f-lp f-lost">
      <a aria-label="Floor home" href="/">
        <FloorLogo className="f-logo" />
      </a>

      <p className="f-eyebrow">404</p>
      <h1 className="f-h2">
        Page <em>not found.</em>
      </h1>
      <p>Check the address or try searching the docs.</p>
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
