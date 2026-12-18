'use client';

import { useState } from 'react';
import { ArrowRight, ChevronDown, RotateCcw } from 'lucide-react';
import { START } from '@/components/landing/data';
import { cost, estimate, monthlyFee } from '@/lib/pricing';

const examples = {
  Idle: { millions: '0', gbHours: '0' },
  'Side project': { millions: '1', gbHours: '50' },
  'Web app': { millions: '20', gbHours: '500' },
  'Busy API': { millions: '60', gbHours: '1500' },
  'High traffic': { millions: '200', gbHours: '6000' },
};
const initial = examples['Web app'];

type UsageFieldProps = {
  label: string;
  unit: string;
  value: string;
  max: number;
  step: number;
  onChange: (value: string) => void;
};

function UsageField({ label, unit, value, max, step, onChange }: UsageFieldProps) {
  // The slider covers common workloads. Manual entry can go beyond that scale.
  const scale = Math.max(max, Math.ceil(Number(value)));
  return (
    <div className="f-usage-field">
      <label>
        {label}
        <span>
          <input
            type="number"
            min={0}
            placeholder="0"
            step="any"
            inputMode="decimal"
            aria-label={label + ' in ' + unit}
            value={value}
            onChange={({ target }) => onChange(target.valueAsNumber < 0 ? '0' : target.value)}
          />
          {unit}
        </span>
      </label>
      <input
        type="range"
        aria-label={'Adjust ' + label.toLowerCase()}
        aria-valuetext={Number(value) + ' ' + unit}
        min={0}
        max={scale}
        step={step}
        value={Number(value)}
        onChange={({ target }) => onChange(target.value)}
        style={{ backgroundSize: `${(Number(value) / scale) * 100}% 4px` }}
      />
    </div>
  );
}

export function Calculator() {
  const [usage, setUsage] = useState(initial);
  const [alwaysOn, setAlwaysOn] = useState(false);
  const { totals, lowest, savings } = estimate(Number(usage.millions), Number(usage.gbHours), alwaysOn);

  const metered = totals[0];
  let comparison = alwaysOn
    ? 'No single plan is cheapest across the full always-on price range.'
    : 'Two or more plans share the lowest estimate.';
  if (lowest === metered) {
    comparison = 'Pay as you go costs the least at this usage.';
  } else if (lowest && savings) {
    comparison = `${lowest.plan.name} saves ${savings} vs. pay as you go.`;
  }
  return (
    <section id="calculator" className="f-estimator" aria-labelledby="estimate-title">
      <h2 id="estimate-title" className="f-h2">
        Estimate your <em>monthly cost.</em>
      </h2>
      <div className="f-estimate-grid">
        <div className="f-usage">
          <div className="f-samples">
            {Object.entries(examples).map(([name, values]) => (
              <button
                type="button"
                key={name}
                aria-pressed={
                  usage.millions === values.millions && usage.gbHours === values.gbHours && !alwaysOn
                }
                onClick={() => {
                  setUsage(values);
                  setAlwaysOn(false);
                }}
              >
                {name}
              </button>
            ))}
            <button
              type="button"
              aria-label="Reset estimate"
              title="Reset estimate"
              onClick={() => {
                setUsage(initial);
                setAlwaysOn(false);
              }}
            >
              <RotateCcw size={15} /> Reset
            </button>
          </div>
          <UsageField
            label="Requests"
            unit="million"
            max={200}
            step={0.1}
            value={usage.millions}
            onChange={(millions) => setUsage({ ...usage, millions })}
          />
          <UsageField
            label="Compute"
            unit="GB-hours"
            max={6000}
            step={1}
            value={usage.gbHours}
            onChange={(gbHours) => setUsage({ ...usage, gbHours })}
          />
          <p>1 GB for 1 hour = 1 GB-hour. Include idle runtime if always on is enabled.</p>
          <label className="f-always">
            Always on <span>Included on Pro and Scale</span>
            <input
              type="checkbox"
              role="switch"
              aria-label="Always on"
              checked={alwaysOn}
              onChange={({ target }) => setAlwaysOn(target.checked)}
            />
          </label>
        </div>
        <div className="f-estimate-total">
          <h3>Monthly estimates</h3>
          <output aria-live="polite">{comparison}</output>
          <div className="f-plan-totals">
            {totals.map(({ plan, total, requests, compute }) => (
              <details key={plan.id} data-lowest={plan === lowest?.plan}>
                <summary>
                  <span>{plan.name}</span>
                  <strong>{total}</strong>
                  <ChevronDown size={16} />
                </summary>
                <dl>
                  <div>
                    <dt>Base fee</dt>
                    <dd>{cost(plan.fee)}</dd>
                  </div>
                  <div>
                    <dt>{plan.fee ? 'Extra requests' : 'Requests'}</dt>
                    <dd>{cost(requests)}</dd>
                  </div>
                  <div>
                    <dt>{plan.fee ? 'Extra compute' : 'Compute'}</dt>
                    <dd>{cost(compute)}</dd>
                  </div>
                  <div>
                    <dt>Always on</dt>
                    <dd>{plan.alwaysOn ? 'Included' : alwaysOn ? monthlyFee : 'Off'}</dd>
                  </div>
                </dl>
              </details>
            ))}
          </div>
          <a className="f-btn f-btn-pri" href={START}>
            Request access <ArrowRight size={16} />
          </a>
        </div>
      </div>
    </section>
  );
}
