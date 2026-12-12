import { ArrowRight, BookOpen, ChevronRight } from 'lucide-react';
import { FleetDemo } from './fleet-demo';
import { ToolLogos } from './tool-logos';
import { CHANGES } from './data';

export function Hero() {
  return (
    <>
      <section className="f-hero" id="top">
        <div className="f-wrap">
          <div className="f-intro">
            <a className="f-news" href="#changelog">
              <span>New</span>
              {CHANGES[0].title}
              <ChevronRight size={14} aria-hidden />
            </a>
            <h1>
              The backend for
              <br />
              connected products<span>.</span>
            </h1>
            <p>
              Connect devices, collect telemetry, and roll out firmware with one open-source platform. Run
              Floor on your own server or let us host it.
            </p>
            <div className="f-cta">
              <a className="f-btn f-btn-pri" href="#start">
                Request early access <ArrowRight size={17} aria-hidden />
              </a>
              <a className="f-btn f-btn-out" href="/docs">
                <BookOpen size={17} aria-hidden />
                Read the docs
              </a>
            </div>
          </div>
          <FleetDemo />
        </div>
      </section>
      <ToolLogos />
    </>
  );
}
