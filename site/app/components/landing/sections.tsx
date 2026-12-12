import { ArrowUpRight, Check, Fingerprint, Radio, SquareCode } from 'lucide-react';
import { Icon } from './icons';
import { Install } from './install';

const steps = [
  [
    'Define a device type',
    'Specify what the controller reports, which settings you can change and which commands it accepts.',
  ],
  [
    'Claim the device',
    'Use an auto-approve claim code to enroll a controller immediately, or have a team member review the request.',
  ],
  [
    'Collect telemetry',
    'Floor checks each reading against the device type and stores it in Postgres. Query power use by device or neighborhood.',
  ],
  [
    'Set a rule',
    'When a lamp draws less than 60 W for ten minutes, alert the crew with its ID and location.',
  ],
];

export function DevicesAndHow() {
  return (
    <>
      <section className="f-sec" id="devices">
        <div className="f-wrap">
          <p className="f-eye">Device connectivity</p>
          <h2 className="f-h2">Bring your own hardware.</h2>
          <div className="f-grid">
            <article>
              <Radio />
              <h3>MQTT and HTTPS</h3>
              <p>
                Stream readings over MQTT with a topic tree for each device. Use HTTPS to claim a device and
                get its token.
              </p>
            </article>
            <article>
              <Fingerprint />
              <h3>Device identity</h3>
              <p>
                Each device generates its own key and renews its token every hour. Print one-time claim codes
                on the boxes for easy enrollment.
              </p>
            </article>
            <article>
              <SquareCode />
              <h3>C and Rust SDKs</h3>
              <p>
                Handle keys, token renewal and updates with the{' '}
                <a href="/docs/services/device-sdk-c">C SDK</a> on microcontrollers or the{' '}
                <a href="/docs/services/device-sdk-rust">Rust SDK</a> on Linux gateways.
              </p>
            </article>
          </div>
          <a className="f-more" href="/docs/services/devices-and-mqtt">
            Read the device guide <ArrowUpRight size={16} />
          </a>
        </div>
      </section>
      <section className="f-sec" id="how">
        <div className="f-wrap f-split">
          <div>
            <p className="f-eye">How it works</p>
            <h2 className="f-h2">From a new device to its first alert.</h2>
            <ol className="f-steps">
              {steps.map(([title, text]) => (
                <li key={title}>
                  <h3>{title}</h3>
                  <p>{text}</p>
                </li>
              ))}
            </ol>
          </div>
          <div className="f-packet">
            <div className="f-project">
              <Icon name="devices" />
              Street light controller<span className="f-mono">v3</span>
            </div>
            <pre className="f-mono">
              <span># types/controller-v3.toml</span>
              {'\nname = "Controller v3"\nversion = 1\n\n'}
              <b>[telemetry.power_w]</b>
              {'\nunit = "W"\nexpect_on = [80, 95]\n\n'}
              <b>[telemetry.lamp_on]</b>
              {'\ntype = "bool"'}
            </pre>
            <div className="f-project">
              <Icon name="radio" />
              MQTT<span className="f-mono">GLB-0577</span>
            </div>
            <pre className="f-mono">
              <span>street-lights/GLB-0577/telemetry</span>
              {'\n\n'}
              {'{ "power_w": 86, "lamp_on": true }'}
            </pre>
            <p>
              <Check size={16} />
              Reading within range
            </p>
          </div>
        </div>
      </section>
    </>
  );
}

const replay = [
  23, 27, 41, 42, 44, 44, 27, 24, 18, 33, 38, 42, 44, 100, 32, 20, 21, 26, 43, 48, 43, 37, 29, 19, 24, 25, 38,
  42, 51, 38, 30, 25, 20, 33, 36, 46, 51, 38, 27, 22, 23, 26, 43, 43, 43, 39, 33, 27, 24, 30, 42, 49, 48, 40,
  29, 21,
];
const waves = [
  ['Wave 1', '12 of 12', '100%'],
  ['Wave 2', '124 of 124', '100%'],
  ['Wave 3', 'Paused', '38%'],
  ['Remaining devices', 'Waiting', '0%'],
];

export function Safe() {
  return (
    <section className="f-sec" id="safe">
      <div className="f-wrap">
        <p className="f-eye">Rules and firmware</p>
        <h2 className="f-h2">Test changes before they reach the fleet.</h2>
        <div className="f-grid f-safety">
          <article>
            <h3>Replay a rule</h3>
            <p>
              Run a new rule against the past week of readings to see which devices would have triggered it.
            </p>
            <div className="f-replay">
              <b className="f-mono">lamp-under-power</b>
              <div className="f-bars" aria-hidden="true">
                {replay.map((h, i) => (
                  <i key={i} style={{ height: h + '%' }} />
                ))}
              </div>
              <div className="f-times f-mono">
                {['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].map((day) => (
                  <span key={day}>{day}</span>
                ))}
              </div>
            </div>
            <small>One alert on Tuesday at 18:34 for DHA-2210</small>
          </article>
          <article>
            <h3>Roll out firmware in waves</h3>
            <p>Start with a few devices. Floor pauses the release if the failure rate crosses your limit.</p>
            <div className="f-waves">
              {waves.map(([name, status, width]) => (
                <div key={name}>
                  <span>{name}</span>
                  <span className="f-track">
                    <i style={{ width }} />
                  </span>
                  <span>{status}</span>
                </div>
              ))}
            </div>
            <small>Wave 3 paused at 3.1% failures, above the 2% limit</small>
          </article>
        </div>
      </div>
    </section>
  );
}

export function Run() {
  return (
    <section className="f-sec" id="run">
      <div className="f-wrap f-split">
        <div>
          <p className="f-eye">Deployment</p>
          <h2 className="f-h2">Hosted or self-hosted.</h2>
          <p className="f-sub">
            Install the CLI to connect to hosted Floor, or run Floor on a Linux server you control. One Rust
            binary handles MQTT, rules, logs and alerts, with Postgres for storage.
          </p>
          <a className="f-more" href="/docs/ship/self-host">
            Read the self-hosting guide <ArrowUpRight size={16} />
          </a>
        </div>
        <Install />
      </div>
    </section>
  );
}

const questions = [
  [
    'Do my devices need an SDK?',
    'No. A device needs a P-256 key and MQTT or HTTPS. The C and Rust SDKs can manage the key, claim, hourly token renewal and topics for you.',
  ],
  [
    'How does a device prove it belongs to us?',
    'It uses its own key and a claim code printed on the box. A device without a code waits for someone in the project to approve it.',
  ],
  [
    'How long does Floor keep telemetry?',
    'By default, Floor stores raw readings in Postgres for 30 days and five-minute summaries for a year. You can keep hourly summaries as long as you like.',
  ],
  [
    'Can my AI tools use Floor?',
    'Yes. Floor has an MCP server and provides the docs as Markdown and llms.txt. You choose the projects and permissions that each agent token can access.',
  ],
  [
    'What do I need to self-host?',
    'A Linux server with systemd, Postgres and a hostname. The self-hosting guide covers installation, optional services for files and cameras, and upgrades.',
  ],
];

export function Faq() {
  return (
    <section className="f-sec" id="questions">
      <div className="f-wrap f-split">
        <div>
          <p className="f-eye">FAQ</p>
          <h2 className="f-h2">Common questions</h2>
        </div>
        <div className="f-faq">
          {questions.map(([q, a]) => (
            <details key={q}>
              <summary>
                {q}
                <Icon name="plus" />
              </summary>
              <p>{a}</p>
            </details>
          ))}
        </div>
      </div>
    </section>
  );
}
