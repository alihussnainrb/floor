import { ArrowRight, ArrowUpRight, BookOpen, Cloud, Plus, Server } from 'lucide-react';
import { REPO, START } from './data';

export function Hero() {
  return (
    <section className="f-hero">
      <div className="f-valley" aria-hidden="true" />
      <svg
        className="f-flight"
        width="94"
        height="46"
        viewBox="0 0 94 46"
        aria-hidden="true"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinecap="round"
      >
        <path d="M2 13q6 0 9 4 2-5 8-6" />
        <path d="M43 33q4-1 7 2 2-4 6-4" />
        <path d="M77 6q4 0 6 3 3-4 7-3" />
      </svg>
      <div className="f-wrap f-intro">
        <h1>
          One backend for <em>everything you build.</em>
        </h1>
        <p>
          Postgres, auth, realtime, and deployments in one open‑source platform for apps, AI, and connected
          devices.
        </p>
        <div className="f-buttons">
          <a className="f-btn f-btn-pri" href={START}>
            Get started <ArrowRight size={17} />
          </a>
          <a className="f-btn f-btn-sec" href="/docs">
            <BookOpen size={17} />
            Read docs
          </a>
        </div>
      </div>
    </section>
  );
}

export function Hosting() {
  return (
    <section id="hosting" className="f-wrap f-section f-host">
      <h2 className="f-h2">
        Run Floor <em>your way.</em>
      </h2>
      <div className="f-host-grid">
        <a href={START}>
          <div className="f-paint" />
          <div>
            <h3>
              <Cloud />
              Hosted Floor
            </h3>
            <p>
              Start a project on our infrastructure. We run the servers and Postgres while you ship your app.
            </p>
            <span className="f-link">
              Request access <ArrowRight size={16} />
            </span>
          </div>
        </a>
        <a href="/docs/ship/self-host">
          <div className="f-paint" />
          <div>
            <h3>
              <Server />
              Self-hosted
            </h3>
            <p>
              Keep your code and data on your own infrastructure. Run Floor on a Linux server with Postgres.
            </p>
            <span className="f-link">
              Self-hosting guide <ArrowRight size={16} />
            </span>
          </div>
        </a>
      </div>
    </section>
  );
}

const answers = [
  [
    'What can I build with Floor?',
    <>
      A team workspace with live updates, an assistant that reads receipts, or a dashboard for a connected
      product. Start with the <a href="/docs/start/first-backend">first backend guide</a> and add services as
      you need them.
    </>,
  ],
  [
    'Which languages can I use?',
    <>
      Write the backend in Rust. Floor can generate a{' '}
      <a href="/docs/build/dashboard-client">TypeScript client</a>, Zod schemas and an OpenAPI spec. You can
      also call your HTTP routes from any language.
    </>,
  ],
  [
    'How does Floor work with AI?',
    <>
      Your app can <a href="/docs/services/ai">call language models and read text from images</a> with
      project-level limits. Separately, you can connect a coding assistant to{' '}
      <a href="/docs/build/mcp">Floor’s MCP server</a> to inspect logs and deployments with your permissions.
    </>,
  ],
  [
    'Do I need a hosted account?',
    <>
      You can <a href="/docs/ship/self-host">run your own instance</a> without a hosted account. If you’d like
      us to run Floor for you, <a href={START}>request hosted access</a>.
    </>,
  ],
  [
    'Is Floor open source?',
    <>
      Yes. The source is on <a href={REPO}>GitHub</a> under the Apache 2.0 license. You can inspect, modify
      and run it yourself.
    </>,
  ],
] as const;

export function Questions() {
  return (
    <section className="f-wrap f-section f-faq" id="faq">
      <div>
        <h2 className="f-h2">
          Common <em>questions.</em>
        </h2>
        <a className="f-link" href="/feedback">
          Request a feature <ArrowUpRight size={16} />
        </a>
      </div>
      <div>
        {answers.map(([question, answer]) => (
          <details key={question}>
            <summary>
              {question}
              <Plus size={19} />
            </summary>
            <p>{answer}</p>
          </details>
        ))}
      </div>
    </section>
  );
}

export function Invite() {
  return (
    <section className="f-invite">
      <h2 className="f-h2">
        Start <em>building.</em>
      </h2>
      <div className="f-buttons">
        <a className="f-btn f-btn-pri" href={START}>
          Get started <ArrowRight size={16} />
        </a>
        <a className="f-btn f-btn-sec" href="/docs/start/first-backend">
          Try the quickstart
        </a>
      </div>
    </section>
  );
}
