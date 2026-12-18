// Indicative USD rates for hosted Floor. Keep marketing copy and estimates in sync.
export const rates = {
  millionRequests: 0.3,
  gbHour: 0.012,
  alwaysOn: { low: 3, high: 9 },
} as const;

const currency = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  maximumFractionDigits: 3,
});

export const requestRate = currency.format(rates.millionRequests);
export const computeRate = currency.format(rates.gbHour);
export const monthlyFee = `$${rates.alwaysOn.low}–$${rates.alwaysOn.high}`;

const dollars = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });

function cost(amount: number) {
  return amount > 0 && amount < 0.01 ? '< $0.01' : dollars.format(amount);
}

export function estimate(millions: number, gbHours: number, alwaysOn: boolean) {
  const requests = millions * rates.millionRequests;
  const compute = gbHours * rates.gbHour;
  const usage = requests + compute;
  return {
    requests: cost(requests),
    compute: cost(compute),
    total: alwaysOn
      ? `${cost(usage + rates.alwaysOn.low)}–${cost(usage + rates.alwaysOn.high)}`
      : cost(usage),
  };
}
