'use client';

import { useState } from 'react';
import {
  ArrowRight,
  ArrowUpRight,
  Check,
  GitBranch,
  MountainSnow,
  Table2,
  Sparkles,
  ChevronRight,
} from 'lucide-react';
import { extras, services } from './data';

const examples = {
  Database: {
    heading: 'A Postgres database of your own.',
    story:
      'Give each project its own database and role. Write SQL migrations alongside your Rust code and check queries against the schema at build time.',
    demo: <DatabaseView />,
  },
  Auth: {
    heading: 'Sign-in that feels like your app.',
    story:
      'Design your own sign-in screen. Floor handles accounts and sessions, then checks each user’s roles when they call your backend.',
    demo: (
      <ListView
        title="Sign-in methods"
        rows={[
          ['Passkey', 'Enabled'],
          ['Email link', 'Enabled'],
          ['GitHub', 'Enabled'],
          ['Password', 'Disabled'],
        ]}
      />
    ),
  },
  Realtime: {
    heading: 'Keep every screen in sync.',
    story:
      'Publish changes from Rust over typed channels. Your TypeScript client knows the message shape, and your permissions decide who can subscribe.',
    demo: (
      <ListView
        title="Channel activity"
        rows={[
          ['trail.updated', '10:42:08'],
          ['review.added', '10:42:01'],
          ['photo.uploaded', '10:41:53'],
          ['trail.created', '10:41:26'],
        ]}
      />
    ),
  },
  AI: {
    heading: 'Bring models into your backend.',
    story:
      'Ask a model to draft a description or extract text from an image. Floor manages provider keys, tracks usage and enforces your monthly limits.',
    demo: (
      <div className="f-conversation">
        <p>Describe Cedar Pass in a sentence.</p>
        <div>
          <Sparkles size={18} />A winding 8 km climb through cedar forest opens onto a ridge above the valley.
        </div>
        <small>Chat completion · 1 request</small>
      </div>
    ),
  },
  Deploys: {
    heading: 'From a push to production.',
    story:
      'Deploy from the CLI or GitHub. Floor runs migrations and checks the new release before switching traffic to it.',
    demo: (
      <ListView
        title="Production · main"
        rows={[
          ['Build backend', '12.6s'],
          ['Apply migrations', '1.1s'],
          ['Check health', '0.4s'],
          ['Switch traffic', 'Live'],
        ]}
      />
    ),
  },
  Devices: {
    heading: 'Connect the physical world.',
    story:
      'Bring devices online with MQTT. Send commands, update settings and stream readings into the same project as your app.',
    demo: (
      <ListView
        title="Trail sensors"
        rows={[
          ['Cedar Pass', '18.5 °C'],
          ['Pine Basin', '22.8 °C'],
          ['Willow Lake', '20.4 °C'],
          ['Alpine Ridge', '12.9 °C'],
        ]}
      />
    ),
  },
};

function DatabaseView() {
  const trails = [
    ['01', 'Cedar Pass', '8.0 km'],
    ['02', 'Pine Basin', '4.2 km'],
    ['03', 'Willow Lake', '6.5 km'],
    ['04', 'Alpine Ridge', '12.1 km'],
  ];
  return (
    <div className="f-table">
      <div>
        <Table2 size={16} />
        trails <small>4 rows</small>
      </div>
      <table>
        <thead>
          <tr>
            <th>id</th>
            <th>name</th>
            <th>distance</th>
          </tr>
        </thead>
        <tbody>
          {trails.map((trail) => (
            <tr key={trail[0]}>
              {trail.map((cell) => (
                <td key={cell}>{cell}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ListView({ title, rows }: { title: string; rows: string[][] }) {
  return (
    <div className="f-list">
      <strong>{title}</strong>
      {rows.map(([key, value]) => (
        <div key={key}>
          {value !== 'Disabled' && <Check size={15} />}
          {key}
          <span>{value}</span>
        </div>
      ))}
    </div>
  );
}

export function Platform() {
  const [current, setCurrent] = useState(0);
  const service = services[current];
  const example = examples[service.name];
  return (
    <section className="f-wrap f-section f-platform" id="platform">
      <h2 className="f-h2">
        One project. <em>All the pieces.</em>
      </h2>
      <div className="f-options" role="group" aria-label="Explore platform services">
        {services.map(({ icon: Icon, name }, i) => (
          <button key={name} aria-pressed={current === i} onClick={() => setCurrent(i)}>
            <Icon size={18} />
            {name}
          </button>
        ))}
      </div>
      <div className="f-explore" aria-live="polite">
        <div className="f-explain" key={service.name}>
          <service.icon size={32} strokeWidth={1.5} />
          <h3>{example.heading}</h3>
          <p>{example.story}</p>
          <a href={service.href} className="f-link">
            Explore {service.name} <ArrowRight size={16} />
          </a>
        </div>
        <div className="f-demo">
          <div className="f-window" key={current}>
            <div className="f-toolbar">
              <MountainSnow size={18} /> Trails <ChevronRight size={14} />
              {service.name}
              <small>
                <GitBranch size={13} />
                main
              </small>
            </div>
            {example.demo}
          </div>
          <small className="f-caption">Example project</small>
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
