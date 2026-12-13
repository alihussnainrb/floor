'use client';

import { useEffect, useState } from 'react';
import {
  MousePointerClick,
  ListFilter,
  Search,
  Send,
  ArrowUpRight,
  Check,
  CircleDashed,
  GitBranch,
  LoaderCircle,
  Orbit,
  Play,
  SquareTerminal,
} from 'lucide-react';
import { Hardware } from './infrastructure';
import { extras, services } from './data';
import './platform.css';

const examples = {
  Database: {
    title: 'Postgres',
    story:
      'Keep SQL migrations with your Rust code. Floor checks queries against your project’s schema at build time.',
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
      'Publish shared updates from Rust to typed channels. Use a WebSocket with permission checks for private events.',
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
      'Push to GitHub or run floor deploy. Floor applies migrations and checks the release before switching traffic.',
  },
  Devices: {
    title: 'Devices',
    story:
      'Connect hardware over MQTT. Stream readings and send commands from the same backend that runs your app.',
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

const stages = ['Build', 'Migrate', 'Health check', 'Go live'];
const messages = ['Compiling orbit-api', 'Applying SQL migrations', 'GET /api/health', 'Routing requests'];
const order = [...services].sort((a, b) => Number(b.name === 'Deploys') - Number(a.name === 'Deploys'));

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
    <div className="f-release" aria-busy={busy}>
      <div className="f-release-title">
        <div>
          <Orbit size={18} />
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
        {busy ? <SquareTerminal size={15} /> : <span className="f-led" />}
        {busy ? messages[step] + '…' : 'v1.' + release + '.0 is live in production'}
      </div>
    </div>
  );
}

const filters = { Auth: 'Editor', Devices: 'Online', AI: 'Chat' };
type TableName = Exclude<keyof typeof examples, 'Deploys'>;

function Records({ name }: { name: TableName }) {
  const { label, columns, rows } = examples[name];
  const [query, setQuery] = useState('');
  const [events, setEvents] = useState<string[][]>([]);
  const filter = name === 'Database' || name === 'Realtime' ? undefined : filters[name];
  const visible = [...events, ...rows]
    .filter((row) => row.some((cell) => cell.toLowerCase().includes(query.trim().toLowerCase())))
    .slice(0, 4);

  function publish() {
    setEvents((previous) => {
      const last = (previous[0] ?? rows[0])[2];
      const next = new Date('2000-01-01T' + last + 'Z');
      next.setUTCSeconds(next.getUTCSeconds() + 1);
      return [['issues', 'issue.updated', next.toISOString().slice(11, 19)], ...previous.slice(0, 3)];
    });
  }

  return (
    <div className="f-table">
      <div className="f-release-title">
        <div>{label}</div>
        {name === 'Database' && (
          <label className="f-query">
            <Search size={14} />
            <input
              type="search"
              aria-label="Filter rows"
              placeholder="Filter rows"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
        )}
        {name === 'Realtime' && (
          <button type="button" onClick={publish}>
            <Send size={13} />
            Publish
          </button>
        )}
        {filter && (
          <button
            type="button"
            className="f-filter"
            aria-pressed={!!query}
            onClick={() => setQuery(query ? '' : filter)}
          >
            <ListFilter size={15} />
            {filter === 'Editor' ? 'Editors' : filter} only
          </button>
        )}
      </div>
      <table aria-label={label}>
        <thead>
          <tr>
            {columns.map((col) => (
              <th key={col}>{col}</th>
            ))}
          </tr>
        </thead>
        <tbody aria-live="polite">
          {visible.map((row, i) => (
            <tr
              key={row.join('-') + i}
              className={name === 'Realtime' && i === 0 && events.length ? 'f-recent' : undefined}
            >
              {row.map((cell, j) => (
                <td key={j}>
                  {name === 'Auth' && j === 0 && (
                    <span className="f-avatar" aria-hidden="true">
                      {cell[0]}
                    </span>
                  )}
                  {name === 'Devices' && j === 2 && (
                    <span className="f-led" data-offline={cell === 'Offline'} />
                  )}
                  {name === 'AI' && j === 2 && (
                    <span className="f-latency" style={{ width: parseFloat(cell) * 20 }} />
                  )}
                  {cell}
                </td>
              ))}
            </tr>
          ))}
          {!visible.length && (
            <tr>
              <td colSpan={3}>No matching rows</td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}

export function Platform() {
  const [service, setService] = useState(order[0]);
  const example = examples[service.name];

  return (
    <section className="f-wrap f-section f-platform" id="platform">
      <div className="f-section-head">
        <h2 className="f-h2">
          Inside a <em>Floor project.</em>
        </h2>
        <span>
          <MousePointerClick size={17} /> Interactive demo
        </span>
      </div>
      <div className="f-window">
        <div className="f-options f-tab-strip" role="group" aria-label="Explore platform services">
          {order.map((item) => (
            <button
              type="button"
              key={item.name}
              aria-pressed={service === item}
              onClick={() => setService(item)}
            >
              <item.icon size={18} />
              {item.name}
            </button>
          ))}
        </div>
        <div className="f-console">
          <div className="f-visual">
            <Hardware part={service.name.toLowerCase() as Lowercase<typeof service.name>} />
            <div className="f-toolbar">
              <Orbit size={16} />
              Orbit{' '}
              <span>
                <GitBranch size={13} />
                main
              </span>
            </div>
          </div>
          <div className="f-results">
            <div className="f-explain" aria-live="polite">
              <h3>{example.title}</h3>
              <a className="f-link" href={service.href}>
                Read guide <ArrowUpRight size={16} />
              </a>
              <p>{example.story}</p>
            </div>
            <div className="f-example">
              <div hidden={service.name !== 'Deploys'}>
                <Release />
              </div>
              {service.name !== 'Deploys' && <Records key={service.name} name={service.name} />}
            </div>
          </div>
        </div>
      </div>
      <div className="f-more">
        {extras.map(({ name, icon: Icon, desc, href }) => (
          <a key={name} href={href}>
            <span className="f-service-icon">
              <Icon size={21} />
            </span>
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
