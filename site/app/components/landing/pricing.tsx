import { ArrowRight } from 'lucide-react';
import { computeRate, monthlyFee, plans, requestRate } from '@/lib/pricing';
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
            Pricing <em>for every stage.</em>
          </h2>
          <p>
            Pay only when your project runs, or choose a monthly plan with usage included. Always on adds{' '}
            {monthlyFee} per month on Pay as you go and Starter.
          </p>
          <a className="f-link" href="/pricing">
            Compare plans and estimate cost <ArrowRight size={17} />
          </a>
          <small>Proposed rates in USD per project. Extra usage is metered.</small>
        </div>
        <dl>
          {plans.map((plan) => (
            <div key={plan.id}>
              <dt>
                {plan.name}
                <span>
                  {plan.fee === 0
                    ? `${requestRate} / million requests · ${computeRate} / GB-hour`
                    : `${plan.millions}M requests · ${plan.gbHours.toLocaleString('en-US')} GB-hours${plan.alwaysOn ? ' · Always on' : ''}`}
                </span>
              </dt>
              <dd>
                ${plan.fee} <span>{plan.fee === 0 ? '+ usage' : '/ mo'}</span>
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </section>
  );
}
