import { ArrowDown, ArrowRight, ArrowUpRight, Plus } from 'lucide-react';
import { START } from '@/components/landing/data';
import { Hardware } from '@/components/landing/infrastructure';
import { Signals } from '@/components/landing/pricing';
import { computeRate, monthlyFee, requestRate } from '@/lib/pricing';
import { pageMeta } from '@/lib/seo';
import { Calculator } from './calculator';
import './page.css';

const title = 'Pricing · Floor';
const description =
  'Preview hosted Floor pricing. Estimate your monthly cost for requests, compute and the optional always-on add-on.';

export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/pricing' }),
};

const options = [
  {
    name: 'Idle',
    part: 'core',
    amount: '$0',
    unit: 'month',
    text: 'Keep a test project between releases without paying for idle time.',
    action: 'Get started',
    href: START,
    icon: ArrowRight,
  },
  {
    name: 'Pay as you go',
    part: 'realtime',
    amount: requestRate,
    unit: 'million requests',
    text: `Plus ${computeRate} per GB-hour for the memory your project uses while running.`,
    action: 'Estimate cost',
    href: '#calculator',
    icon: ArrowDown,
  },
  {
    name: 'Always on',
    part: 'deploys',
    amount: '+' + monthlyFee,
    unit: 'month',
    text: 'Keep your project running between requests for a flat fee on top of usage.',
    action: 'How it works',
    href: '#always-on',
    icon: ArrowDown,
  },
] as const;

const questions = [
  {
    id: 'always-on',
    question: 'When should I use always on?',
    answer: `Choose always on if your app needs to stay ready between requests. The calculator adds a flat ${monthlyFee} monthly fee to the usage you enter. Leave it off if you want idle periods to stay free.`,
  },
  {
    id: 'compute',
    question: 'What’s a GB-hour?',
    answer: `One GB-hour is 1 GB of memory for one hour. Running with 0.5 GB for two hours costs the same as running with 1 GB for one hour. At the preview rate, either costs ${computeRate}.`,
  },
  {
    id: 'rates',
    question: 'Are these prices final?',
    answer:
      'These are proposed rates in US dollars for hosted Floor. Prices may change before launch. The calculator gives an estimate for one project.',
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
            Pay for <em>what you use.</em>
          </h1>
          <p>Hosted projects are free when idle. When your app runs, you pay for requests and compute.</p>
        </div>
      </header>
      <div className="f-wrap">
        <section aria-label="Hosted Floor pricing" className="f-price-grid">
          {options.map(({ name, part, amount, unit, text, action, href, icon: Icon }) => (
            <article key={name}>
              <Hardware part={part} />
              <h2>{name}</h2>
              <p className="f-price-value">
                {amount} <span>/ {unit}</span>
              </p>
              <p>{text}</p>
              <a className={href === '#calculator' ? 'f-btn f-btn-pri' : 'f-btn f-btn-sec'} href={href}>
                {action} <Icon size={16} />
              </a>
            </article>
          ))}
        </section>
        <p className="f-price-note">Preview rates in USD. Prices may change before launch.</p>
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
              <details key={id} open={id === 'always-on'}>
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
