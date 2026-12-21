// Proposed monthly USD rates for one hosted project. No checkout or billing logic lives here.
export const rates = {
  millionRequests: 0.3,
  gbHour: 0.012,
  alwaysOn: { low: 3, high: 9 },
} as const;

export const plans = [
  {
    id: 'usage',
    name: 'Pay as you go',
    fee: 0,
    millions: 0,
    gbHours: 0,
    alwaysOn: false,
    logs: '24 hours',
    support: 'Community',
  },
  {
    id: 'starter',
    name: 'Starter',
    fee: 9,
    millions: 15,
    gbHours: 500,
    alwaysOn: false,
    logs: '7 days',
    support: 'Community',
  },
  {
    id: 'pro',
    name: 'Pro',
    fee: 29,
    millions: 60,
    gbHours: 1500,
    alwaysOn: true,
    logs: '14 days',
    support: 'Email',
  },
  {
    id: 'scale',
    name: 'Scale',
    fee: 99,
    millions: 200,
    gbHours: 6000,
    alwaysOn: true,
    logs: '30 days',
    support: 'Priority email',
  },
] as const;

export type Plan = (typeof plans)[number];

const currency = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  maximumFractionDigits: 3,
});

export const requestRate = currency.format(rates.millionRequests);
export const computeRate = currency.format(rates.gbHour);
export const monthlyFee = `$${rates.alwaysOn.low}–$${rates.alwaysOn.high}`;

const dollars = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });

export function cost(amount: number) {
  return amount > 0 && amount < 0.01 ? '< $0.01' : dollars.format(amount);
}

function range(low: number, high: number) {
  return low === high ? cost(low) : `${cost(low)}–${cost(high)}`;
}

function cents(amount: number) {
  return Math.round(amount * 100);
}

export function estimate(millions: number, gbHours: number, alwaysOn: boolean) {
  const totals = plans.map((plan) => {
    // The two quotas are independent. Only the excess of each is metered.
    const requests = Math.max(0, millions - plan.millions) * rates.millionRequests;
    const compute = Math.max(0, gbHours - plan.gbHours) * rates.gbHour;
    const subtotal = plan.fee + requests + compute;
    const extra = alwaysOn && !plan.alwaysOn;
    const low = subtotal + (extra ? rates.alwaysOn.low : 0);
    const high = subtotal + (extra ? rates.alwaysOn.high : 0);
    return {
      plan,
      requests,
      compute,
      lowCents: cents(low),
      highCents: cents(high),
      total: range(low, high),
    };
  });

  // The same add-on price applies to all metered options. A plan must win at
  // both ends of the range to qualify. Avoid picking a winner on a rounded tie.
  const lowest = totals.find((item) =>
    totals.every(
      (other) => item === other || (item.lowCents < other.lowCents && item.highCents < other.highCents),
    ),
  );
  const metered = totals[0];
  const savings =
    lowest && lowest !== metered
      ? range((metered.lowCents - lowest.lowCents) / 100, (metered.highCents - lowest.highCents) / 100)
      : undefined;
  return { totals, lowest, savings };
}
