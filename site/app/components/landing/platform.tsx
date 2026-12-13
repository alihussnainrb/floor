'use client';

import { useEffect, useState } from 'react';
import {
  ArrowRight,
  ArrowUpRight,
  Check,
  ChevronRight,
  CircleDashed,
  GitBranch,
  LoaderCircle,
  Orbit,
  Play,
  SquareTerminal,
} from 'lucide-react';
import { extras, services } from './data';
import './platform.css';

const examples = {
  Database: {
    title: 'Postgres',
    story:
      'Give every project its own database and role. Keep migrations with your Rust code and check queries against the schema at build time.',
    label: 'public.issues',
    columns: ['id', 'title', 'status'],
    rows: [
      ['289', 'Add workspace search', 'In progress'],
      ['288', 'Update sign-in flow', 'Done'],
      ['287', 'Enable file previews', 'Review'],
      ['286', 'Export activity', 'Done'],
    ],
  },
  Auth: {
    title: 'Authentication',
    story:
      'Design your sign-in screen. Floor handles accounts, sessions, and role checks on your API routes.',
    label: 'Users',
    columns: ['User', 'Method', 'Role'],
    rows: [
      ['Alex Chen', 'Passkey', 'Admin'],
      ['Jamie Kim', 'GitHub', 'Editor'],
      ['Lee Park', 'Email link', 'Editor'],
      ['Mika Lee', 'Passkey', 'Member'],
    ],
  },
  Realtime: {
    title: 'Realtime',
    story:
      'Publish changes from Rust to typed channels. Your TypeScript client knows what to expect and your permissions determine who receives it.',
    label: 'Channel activity',
    columns: ['Channel', 'Event', 'Time'],
    rows: [
      ['issues', 'issue.created', '10:42:08'],
      ['reviews', 'review.added', '10:42:01'],
      ['files', 'file.uploaded', '10:41:53'],
      ['issues', 'issue.closed', '10:41:26'],
    ],
  },
  AI: {
    title: 'AI usage',
    story:
      'Call models or extract text from images. Floor manages keys, records usage, and enforces project limits.',
    label: 'Model requests',
    columns: ['Task', 'Type', 'Time'],
    rows: [
      ['Summarize issue', 'Chat', '1.21s'],
      ['Scan receipt', 'OCR', '0.78s'],
      ['Draft release notes', 'Chat', '2.42s'],
      ['Suggest labels', 'Chat', '0.46s'],
    ],
  },
  Deploys: {
    title: 'Deployments',
    story:
      'Push to GitHub or run floor deploy. Floor applies migrations and checks the new release before switching traffic.',
    label: '',
    columns: [],
    rows: [],
  },
  Devices: {
    title: 'Devices',
    story:
      'Connect hardware over MQTT. Stream events, update settings, and send commands from the same backend that runs your app.',
    label: 'Registered devices',
    columns: ['Device', 'Location', 'State'],
    rows: [
      ['Display 01', 'Studio', 'Online'],
      ['Display 02', 'Meeting room', 'Online'],
      ['Display 03', 'Office', 'Offline'],
      ['Display 04', 'Lobby', 'Online'],
    ],
  },
};

const stages = ['Build backend', 'Run migrations', 'Check health', 'Switch traffic'];
const messages = ['Compiling orbit-api', 'Applying SQL migrations', 'GET /api/health', 'Routing requests'];
const order = [services[4], services[0], services[1], services[2], services[3], services[5]];

function Release() {
  const [step, setStep] = useState(stages.length);
  const [release, setRelease] = useState(42);
  const busy = step < stages.length;
  useEffect(() => {
    if (!busy) return;
    const timer = setTimeout(() => setStep(step + 1), 800);
    return () => clearTimeout(timer);
  }, [step, busy]);

  return (
    <div className="f-release">
      <div className="f-release-title">
        <div>
          orbit-api <span>v1.{release}.0</span>
        </div>
        <button
          type="button"
          disabled={busy}
          onClick={() => {
            setRelease(release + 1);
            setStep(0);
          }}
        >
          {busy ? <LoaderCircle className="f-spin" size={15} /> : <Play size={13} fill="currentColor" />}
          {busy ? 'Deploying…' : 'Run demo'}
        </button>
      </div>
      <ol className="f-flow">
        {stages.map((name, i) => (
          <li key={name} data-state={step > i ? 'done' : step === i ? 'active' : 'waiting'}>
            <div>
              {step > i ? (
                <Check size={16} />
              ) : step === i ? (
                <LoaderCircle size={16} className="f-spin" />
              ) : (
                <CircleDashed size={16} />
              )}
            </div>
            {name}
          </li>
        ))}
      </ol>
      <div className="f-output" role="status">
        <SquareTerminal size={16} />
        {busy ? messages[step] + '…' : 'v1.' + release + '.0 is live in production'}
      </div>
    </div>
  );
}

export function Platform() {
  const [current, setCurrent] = useState(0);
  const service = order[current];
  const example = examples[service.name];
  return (
    <section className="f-wrap f-section f-platform" id="platform">
      <h2 className="f-h2">
        Inside <em>a Floor project.</em>
      </h2>
      <div className="f-window">
        <div className="f-toolbar">
          <Orbit size={20} />
          Orbit
          <ChevronRight size={15} />
          {service.name}
          <span>
            <GitBranch size={14} /> main
          </span>
          <small>Interactive demo</small>
        </div>
        <div className="f-console">
          <div className="f-options" role="group" aria-label="Explore platform services">
            {order.map(({ icon: Icon, name }, i) => (
              <button key={name} aria-pressed={current === i} onClick={() => setCurrent(i)}>
                <Icon size={17} />
                {name}
              </button>
            ))}
          </div>
          <div className="f-results">
            <div hidden={service.name !== 'Deploys'}>
              <Release />
            </div>
            {service.name !== 'Deploys' && (
              <div className="f-table" key={service.name}>
                <div>
                  {example.label}
                  <small>4 records</small>
                </div>
                <table>
                  <thead>
                    <tr>
                      {example.columns.map((col) => (
                        <th key={col}>{col}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {example.rows.map((row) => (
                      <tr key={row[0]}>
                        {row.map((cell, i) => (
                          <td key={i}>{cell}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>
          <div className="f-explain" aria-live="polite">
            <service.icon size={27} />
            <h3>{example.title}</h3>
            <p>{example.story}</p>
            <a className="f-link" href={service.href}>
              Read the guide <ArrowRight size={15} />
            </a>
          </div>
        </div>
      </div>
      <div className="f-more">
        {extras.map(({ name, icon: Icon, desc, href }) => (
          <a href={href} key={name}>
            <Icon size={21} />
            <div>
              {name}
              <span>{desc}</span>
            </div>
            <ArrowUpRight size={16} />
          </a>
        ))}
      </div>
    </section>
  );
}
