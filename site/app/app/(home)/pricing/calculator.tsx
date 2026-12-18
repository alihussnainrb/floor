'use client';

import { useState } from 'react';
import { ArrowRight, RotateCcw } from 'lucide-react';
import { START } from '@/components/landing/data';
import { computeRate, estimate, monthlyFee, requestRate } from '@/lib/pricing';

const examples = {
  Idle: { millions: '0', gbHours: '0' },
  'Side project': { millions: '1', gbHours: '50' },
  'Busy API': { millions: '20', gbHours: '500' },
};
const initial = examples['Side project'];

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
  const costs = estimate(Number(usage.millions), Number(usage.gbHours), alwaysOn);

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
              <RotateCcw size={16} />
            </button>
          </div>
          <UsageField
            label="Requests"
            unit="million"
            max={25}
            step={0.1}
            value={usage.millions}
            onChange={(millions) => setUsage({ ...usage, millions })}
          />
          <UsageField
            label="Compute"
            unit="GB-hours"
            max={500}
            step={1}
            value={usage.gbHours}
            onChange={(gbHours) => setUsage({ ...usage, gbHours })}
          />
          <p>1 GB of memory running for 1 hour = 1 GB-hour.</p>
          <label className="f-always">
            Always on <span>+{monthlyFee}/mo</span>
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
          <h3>Estimated monthly total</h3>
          <output aria-label="Estimated monthly total in USD">{costs.total}</output>
          <dl>
            <div>
              <dt>
                Requests <span>{requestRate} / million</span>
              </dt>
              <dd>{costs.requests}</dd>
            </div>
            <div>
              <dt>
                Compute <span>{computeRate} / GB-hour</span>
              </dt>
              <dd>{costs.compute}</dd>
            </div>
            <div>
              <dt>Always on</dt>
              <dd>{alwaysOn ? monthlyFee : 'Off'}</dd>
            </div>
          </dl>
          <a className="f-btn f-btn-pri" href={START}>
            Request access <ArrowRight size={16} />
          </a>
        </div>
      </div>
    </section>
  );
}
