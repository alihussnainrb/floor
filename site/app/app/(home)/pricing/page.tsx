import { ArrowDown, ArrowRight, ArrowUpRight, Calculator as CalculatorIcon, Check, Plus } from 'lucide-react';
import { START } from '@/components/landing/data';
import { Hardware, type Part } from '@/components/landing/infrastructure';
import { Signals } from '@/components/landing/pricing';
import { computeRate, monthlyFee, plans, requestRate, type Plan } from '@/lib/pricing';
import { pageMeta } from '@/lib/seo';
import { Calculator } from './calculator';
import './page.css';

const title = 'Pricing · Floor';
const description =
  'Compare pay-as-you-go hosting with Starter, Pro and Scale. Estimate your monthly Floor bill for requests, compute and always-on hosting.';

export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/pricing' }),
};

const cards: Record<Plan['id'], { part: Part; text: string }> = {
  usage: { part: 'core', text: 'For experiments and occasional traffic. Free when idle.' },
  starter: { part: 'realtime', text: 'For small apps with steady traffic and regular releases.' },
  pro: { part: 'deploys', text: 'For production apps that need to stay ready between requests.' },
  scale: { part: 'cloud', text: 'For high-volume APIs and teams that need priority support.' },
};

function PlanCard({ plan }: { plan: Plan }) {
  const { part, text } = cards[plan.id];
  const featured = plan.id === 'pro';
  const features = [
    plan.millions ? `${plan.millions}M requests` : `${requestRate} / million requests`,
    plan.gbHours ? `${plan.gbHours.toLocaleString('en-US')} GB-hours` : `${computeRate} / GB-hour`,
    plan.alwaysOn ? 'Always on included' : `Always on +${monthlyFee}/mo`,
  ];
  return (
    <article data-plan={plan.id}>
      <Hardware part={part} />
      <h2>{plan.name}</h2>
      <p className="f-price-value">
        ${plan.fee} <span>{plan.fee ? '/ month' : 'base + usage'}</span>
      </p>
      <p>{text}</p>
      <ul>
        {features.map((feature) => (
          <li key={feature}>
            <Check size={16} />
            {feature}
          </li>
        ))}
      </ul>
      <a className={featured ? 'f-btn f-btn-pri' : 'f-btn f-btn-sec'} href={START}>
        Get started <ArrowRight size={16} />
      </a>
    </article>
  );
}

const rows: { label: string; value: (plan: Plan) => string; shared?: boolean }[] = [
  { label: 'Monthly base fee', value: (plan) => `$${plan.fee}` },
  { label: 'Included requests', value: (plan) => (plan.millions ? `${plan.millions} million` : 'Metered') },
  {
    label: 'Included compute',
    value: (plan) => (plan.gbHours ? `${plan.gbHours.toLocaleString('en-US')} GB-hours` : 'Metered'),
  },
  { label: 'Always on', value: (plan) => (plan.alwaysOn ? 'Included' : `+${monthlyFee}/mo`) },
  { label: 'Log history', value: (plan) => plan.logs },
  { label: 'Support', value: (plan) => plan.support },
  { label: 'Additional requests', value: () => `${requestRate} / million`, shared: true },
  { label: 'Additional compute', value: () => `${computeRate} / GB-hour`, shared: true },
];

function Comparison() {
  return (
    <section className="f-plan-compare" id="compare" aria-labelledby="compare-title">
      <div className="f-compare-head">
        <h2 className="f-h2" id="compare-title">
          Compare <em>plans.</em>
        </h2>
        <label>
          <input type="checkbox" /> Show differences only
        </label>
      </div>
      <p className="f-table-hint">Scroll across to compare all four plans.</p>
      <div className="f-compare-scroll" role="region" aria-label="Monthly plan comparison" tabIndex={0}>
        <table>
          <caption className="sr-only">Proposed monthly pricing and features per hosted project</caption>
          <thead>
            <tr>
              <th scope="col">Per project</th>
              {plans.map(({ name, id }) => (
                <th key={id} scope="col" data-plan={id}>
                  {name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map(({ label, value, shared }) => (
              <tr key={label} data-shared={shared}>
                <th scope="row">{label}</th>
                {plans.map((plan) => (
                  <td key={plan.id} data-plan={plan.id}>
                    {value(plan)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="f-price-note">
        Requests and compute have separate monthly allowances. Only usage above each allowance costs extra.
      </p>
    </section>
  );
}

const questions = [
  {
    id: 'allowances',
    question: 'What happens if I go over my plan?',
    answer: `Extra requests cost ${requestRate} per million and extra compute costs ${computeRate} per GB-hour. If you exceed only the request allowance, you pay only for those extra requests. Unused allowances reset each month.`,
  },
  {
    id: 'idle',
    question: 'Do I pay for an idle project?',
    answer:
      'On Pay as you go, an idle project is free with always on switched off. Starter, Pro and Scale have a monthly base fee even if you use none of the included requests or compute.',
  },
  {
    id: 'always-on',
    question: 'What does always on include?',
    answer: `Always on keeps your project running between requests. The proposed fee is ${monthlyFee} per month on Pay as you go and Starter. Pro and Scale include the option. Running time still counts toward compute usage.`,
  },
  {
    id: 'compute',
    question: 'What’s a GB-hour?',
    answer: `One GB-hour is 1 GB of memory for one hour. Running with 0.5 GB for two hours uses the same amount. At the preview rate, either costs ${computeRate} outside your allowance.`,
  },
  {
    id: 'rates',
    question: 'Are these prices final?',
    answer:
      'These plans, prices and features are proposals for hosted Floor. They may change before launch. The calculator estimates one project in US dollars and excludes third-party services such as AI model usage.',
  },
  {
    id: 'self-hosting',
    question: 'What if I self-host?',
    answer: (
      <>
        Floor is open source. You can <a href="/docs/ship/self-host">run it on your own server</a> and pay
        your infrastructure provider directly. Hosted Floor rates don’t apply.
      </>
    ),
  },
];

export default function PricingPage() {
  return (
    <main id="main" className="f-pricing">
      <header className="f-price-intro">
        <Signals />
        <Signals />
        <div className="f-wrap">
          <span>Pricing preview</span>
          <h1 className="f-h2">
            Choose <em>your plan.</em>
          </h1>
          <p>Pay as you go or choose a monthly plan with requests and compute included.</p>
          <div className="f-price-jumps">
            <a className="f-link" href="#compare">
              Compare plans <ArrowDown size={15} />
            </a>
            <a className="f-link" href="#calculator">
              <CalculatorIcon size={16} /> Estimate cost
            </a>
          </div>
        </div>
      </header>
      <div className="f-wrap">
        <section aria-label="Hosted Floor pricing" className="f-price-grid">
          {plans.map((plan) => (
            <PlanCard key={plan.id} plan={plan} />
          ))}
        </section>
        <p className="f-price-note">
          Proposed plans in USD per project. Extra usage is metered. Prices and features may change.
        </p>
        <Comparison />
        <Calculator />
        <section className="f-section f-faq" aria-labelledby="pricing-questions">
          <div>
            <h2 className="f-h2" id="pricing-questions">
              Pricing <em>questions.</em>
            </h2>
            <a className="f-link" href="/feedback">
              Send feedback <ArrowUpRight size={16} />
            </a>
          </div>
          <div>
            {questions.map(({ id, question, answer }) => (
              <details key={id} open={id === 'allowances'}>
                <summary>
                  {question}
                  <span>
                    <Plus size={18} />
                  </span>
                </summary>
                <p id={id}>{answer}</p>
              </details>
            ))}
          </div>
        </section>
      </div>
    </main>
  );
}
