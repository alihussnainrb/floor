import assert from 'node:assert/strict';
import { test } from 'node:test';
import { estimate } from '../lib/pricing.ts';

test('idle projects have no metered charges and retain monthly fees', () => {
  const { totals, lowest } = estimate(0, 0, false);
  assert.deepEqual(
    totals.map((item) => item.total),
    ['$0.00', '$9.00', '$29.00', '$99.00'],
  );
  assert.equal(lowest.plan.id, 'usage');
});

test('each monthly plan wins at its full allowances', () => {
  for (const [requests, compute, plan, savings] of [
    [15, 500, 'starter', '$1.50'],
    [60, 1500, 'pro', '$7.00'],
    [200, 6000, 'scale', '$33.00'],
  ]) {
    const result = estimate(requests, compute, false);
    assert.equal(result.lowest.plan.id, plan);
    assert.equal(result.savings, savings);
  }
});

test('requests and compute each have an independent allowance', () => {
  assert.equal(estimate(20, 100, false).totals[1].total, '$10.50');
  assert.equal(estimate(10, 600, false).totals[1].total, '$10.20');
  assert.equal(estimate(20, 600, false).totals[1].total, '$11.70');
  assert.equal(estimate(200, 0, false).lowest.plan.id, 'usage');
});

test('the same always-on charge applies to pay as you go and Starter only', () => {
  const { totals, savings } = estimate(60, 1500, true);
  assert.deepEqual(
    totals.map((item) => item.total),
    ['$39.00–$45.00', '$37.50–$43.50', '$29.00', '$99.00'],
  );
  assert.equal(savings, '$10.00–$16.00');
  assert.equal(estimate(20, 500, true).savings, '$1.50');
});

test('avoid recommending a plan on ties or when the add-on can change the winner', () => {
  for (const result of [estimate(10, 500, false), estimate(10.01, 500, false), estimate(40, 1000, true)]) {
    assert.equal(result.lowest, undefined);
    assert.equal(result.savings, undefined);
  }
});
