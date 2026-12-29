import { ArrowRight, ArrowUpRight, BookOpen, Cloud, Plus, Server } from 'lucide-react';
import { headline } from '@/lib/seo';
import { REPO, START } from './data';

import { WatchDemo } from './watch-demo';
import { Stack } from './stack';
import { Hardware } from './infrastructure';

export function Hero() {
  return (
    <section className="f-hero">
      <div className="f-wrap f-lead">
        <div className="f-intro">
          <div className="f-hero-links">
            <a className="f-source" href={REPO}>
              <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden="true">
                <path
                  fill="currentColor"
                  stroke="none"
                  d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"
                />
              </svg>
              <span>
                <span className="f-source-prefix">Open source on </span>GitHub
              </span>
              <ArrowUpRight size={14} />
            </a>
            <WatchDemo />
          </div>
          <h1>
            {headline[0]}
            <br />
            <em>{headline[1]}</em>
          </h1>
          <p>
            Connect your devices, and your AI agent can read their data, find what’s wrong and update the
            fleet. The backend and database are built in. Run it in our cloud or yours.
          </p>
          <div className="f-buttons">
            <a className="f-btn f-btn-pri" href={START}>
              Start building <ArrowRight size={17} />
            </a>
            <a className="f-btn f-btn-sec" href="/docs">
              <BookOpen size={17} />
              Read docs
            </a>
          </div>
        </div>
        <Stack />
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
          <Hardware part="cloud" />
          <div>
            <h3>
              <Cloud />
              Hosted Floor
            </h3>
            <p>Create a project and push your code. We run the servers and manage Postgres for you.</p>
            <span className="f-link">
              Request access <ArrowRight size={16} />
            </span>
          </div>
        </a>
        <a href="/docs/ship/self-host">
          <Hardware part="local" />
          <div>
            <h3>
              <Server />
              Self-hosted
            </h3>
            <p>
              Run Floor on your own Linux server with Postgres. Keep your code and data on your
              infrastructure.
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
      <div className="f-faq-copy">
        <Hardware part="question" />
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
              <span>
                <Plus size={18} />
              </span>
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
      <Hardware part="core" />
      <h2 className="f-h2">
        Ship your <em>first backend.</em>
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
