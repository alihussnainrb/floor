'use client';

import { useState } from 'react';
import {
  Activity,
  Check,
  ChevronRight,
  Cpu,
  LockKeyhole,
  Monitor,
  Terminal,
  TriangleAlert,
} from 'lucide-react';
import { Mark } from './icons';

// The same sample fleet is visible to the console and to the MCP client.
const devices = [
  {
    id: 'DHA-2210',
    watts: 4,
    area: 'DHA Phase 5',
    issue: true,
    readings: [86, 85, 87, 84, 85, 85, 87, 86, 85, 4, 4, 4, 4, 4, 4, 4],
  },
  {
    id: 'GLB-0577',
    watts: 86,
    area: 'Main Boulevard',
    issue: false,
    readings: [85, 84, 85, 84, 86, 88, 85, 86, 84, 87, 84, 85, 87, 85, 87, 86],
  },
  {
    id: 'DHA-2211',
    watts: 84,
    area: 'DHA Phase 5',
    issue: false,
    readings: [82, 81, 83, 86, 81, 83, 81, 80, 82, 84, 83, 87, 86, 84, 82, 84],
  },
];

function Fleet() {
  const [device, select] = useState(devices[0]);
  const line = device.readings.map((value, i) => [i * 32, 140 - value * 1.4].join(',')).join(' ');
  return (
    <div className="f-fleet">
      <div className="f-project">
        <Mark size={19} /> Street lights <ChevronRight size={15} /> Fleet
        <span className="f-mono">Demo project</span>
      </div>
      <div className="f-fleet-grid">
        <div className="f-list">
          <h3>Devices</h3>
          {devices.map((d) => (
            <button type="button" key={d.id} onClick={() => select(d)} aria-pressed={device === d}>
              <Cpu size={18} aria-hidden />
              <span>
                <b className="f-mono">{d.id}</b>
                <small>{d.area}</small>
              </span>
              {d.issue ? (
                <TriangleAlert size={16} className="f-alert" aria-label="Alert" />
              ) : (
                <Check size={16} aria-label="Normal" />
              )}
              {d.watts} W
            </button>
          ))}
        </div>
        <div className="f-plot" aria-live="polite">
          <h3>
            <Activity size={17} />
            Power draw<span className="f-mono">{device.id}</span>
          </h3>
          <div
            className="f-graph"
            role="img"
            aria-label={
              device.issue
                ? 'Power fell from 85 to 4 watts at 18:24'
                : 'Power stayed above the 60 watt threshold'
            }
          >
            <svg viewBox="0 0 480 140" preserveAspectRatio="none" aria-hidden="true">
              <defs>
                <linearGradient id="chart" x1="0" x2="0" y1="0" y2="1">
                  <stop stopColor="currentColor" stopOpacity=".24" />
                  <stop offset="1" stopColor="currentColor" stopOpacity="0" />
                </linearGradient>
              </defs>
              <path d="M0 56H480" stroke="#eac58a" strokeDasharray="4 5" />
              <polygon points={'0,140 ' + line + ' 480,140'} fill="url(#chart)" />
              <polyline
                points={line}
                fill="none"
                stroke="currentColor"
                strokeWidth="2"
                vectorEffect="non-scaling-stroke"
              />
            </svg>
            <span>60 W</span>
          </div>
          <div className="f-times f-mono">
            <span>18:06</span>
            <span>18:16</span>
            <span>18:26</span>
            <span>18:36</span>
          </div>
          {device.issue ? (
            <p className="f-alert">
              <TriangleAlert size={16} />
              Power fell to 4 W at 18:24. The rule fired ten minutes later.
            </p>
          ) : (
            <p>
              <Check size={16} />
              This lamp is drawing {device.watts} W, within its expected range of 80–95 W.
            </p>
          )}
        </div>
      </div>
    </div>
  );
}

function Agent() {
  return (
    <div className="f-fleet">
      <div className="f-project">
        <Terminal size={18} />
        Street lights
        <ChevronRight size={15} />
        MCP<span className="f-mono">Demo project</span>
      </div>
      <div className="f-fleet-grid">
        <div className="f-scope">
          <h3>
            <LockKeyhole size={16} />
            Token permissions
          </h3>
          <p>Give your agent access to specific projects and services. Floor logs every call.</p>
          <ul>
            {['Devices', 'Telemetry', 'Rules'].map((label) => (
              <li key={label}>
                {label}
                <span className="f-mono">read</span>
              </li>
            ))}
          </ul>
        </div>
        <div className="f-answer">
          <h3>Why is pole 2210 dark?</h3>
          <ol className="f-mono">
            <li>
              <Check size={15} />
              Found controller DHA-2210
            </li>
            <li>
              <Check size={15} />
              Checked power readings against nearby lamps
            </li>
            <li>
              <Check size={15} />
              Read the lamp-under-power alert
            </li>
          </ol>
          <p>
            The lamp is switched on, but its power dropped to 4 W at 18:24. The next pole is drawing 84 W.
            Check the fitting on pole 2210 first.
          </p>
        </div>
      </div>
    </div>
  );
}

export function Ways() {
  const [agent, setAgent] = useState(false);
  return (
    <section className="f-sec" id="product">
      <div className="f-wrap">
        <div className="f-head">
          <div>
            <p className="f-eye">Fleet monitoring</p>
            <h2 className="f-h2">Which streetlight went dark?</h2>
            <p className="f-sub">Check the power readings in the console or ask your agent through MCP.</p>
          </div>
          <div className="f-seg" role="group" aria-label="Explore the example fleet">
            <button type="button" aria-pressed={!agent} onClick={() => setAgent(false)}>
              <Monitor size={16} />
              Console
            </button>
            <button type="button" aria-pressed={agent} onClick={() => setAgent(true)}>
              <Terminal size={16} />
              Agent
            </button>
          </div>
        </div>
        {agent ? <Agent /> : <Fleet />}
      </div>
    </section>
  );
}
