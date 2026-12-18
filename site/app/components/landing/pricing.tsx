import { Activity, ArrowRight, Cpu, Power } from 'lucide-react';
import { computeRate, monthlyFee, requestRate } from '@/lib/pricing';
import './pricing.css';

// A bundle of signal traces, rendered as a static graphic with a moving highlight.
export function Signals() {
  return (
    <svg aria-hidden="true" className="f-signals" viewBox="0 0 580 300" fill="none">
      {Array.from({ length: 32 }, (_, i) => {
        const y = i * 5;
        return (
          <path
            key={i}
            d={`M-10 ${50 + y} C200 ${340 - y}, 245 ${-70 + y * 1.7}, 380 ${128 + y * 0.52} S520 ${190 - y * 0.5}, 601 145`}
            strokeOpacity={i % 8 === 0 ? 0.74 : 0.34}
          />
        );
      })}
      <path className="f-signal" pathLength={100} d="M-10 90 C200 300 245 -2 380 149 S520 170 601 145" />
    </svg>
  );
}

export function PricingSummary() {
  return (
    <section id="pricing" className="f-rates" aria-labelledby="rates-title">
      <Signals />
      <div className="f-wrap f-section">
        <div>
          <h2 className="f-h2" id="rates-title">
            Pay for <em>what you use.</em>
          </h2>
          <p>Hosted projects are free when idle. Preview rates are in USD and may change.</p>
          <a className="f-link" href="/pricing">
            View pricing and calculator <ArrowRight size={17} />
          </a>
        </div>
        <dl>
          <div>
            <dt>
              <Activity /> Requests
            </dt>
            <dd>
              {requestRate} <span>per million</span>
            </dd>
          </div>
          <div>
            <dt>
              <Cpu /> Compute
            </dt>
            <dd>
              {computeRate} <span>per GB-hour</span>
            </dd>
          </div>
          <div>
            <dt>
              <Power /> Always on
            </dt>
            <dd>
              +{monthlyFee} <span>per month</span>
            </dd>
          </div>
        </dl>
      </div>
    </section>
  );
}
