// The timing judge (tests/timing.ts): pure, no stack needed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { judge, median, robustSd } from './timing.ts';

const O = { z: 3, minThreshold: 2, maxThreshold: 10 };
// Deterministic noise: a fixed pseudo-random sequence around a centre.
const noise = (n: number, centre: number, amp: number, seed = 1) => {
  let x = seed;
  return Array.from({ length: n }, () => { x = (x * 48271) % 2147483647; return centre + amp * ((x / 2147483647) * 2 - 1); });
};

test('median and robust spread', () => {
  assert.equal(median([3, 1, 2]), 2);
  assert.equal(median([4, 1, 3, 2]), 2.5);
  assert.equal(robustSd([10, 10, 10, 10]), 0);
  assert.ok(Math.abs(robustSd([1, 2, 3, 4, 100]) - 1.4826) < 1e-9, 'an outlier does not widen the spread');
});

test('same distribution: similar; a leak of the size measured without the protection: not similar', () => {
  const known = noise(40, 20, 6, 7);
  assert.ok(judge({ known, unknown: noise(40, 20, 6, 11) }, O).similar);
  const leak = judge({ known, unknown: noise(40, 2, 6, 11) }, O);   // 18 ms gap, the smallest mutant gap
  assert.equal(leak.noisy, false);
  assert.equal(leak.similar, false);
});

test('the threshold follows the spread, never below the floor', () => {
  assert.equal(judge({ known: noise(40, 20, 0.1), unknown: noise(40, 20, 0.1, 3) }, O).threshold, 2);
  const wide = judge({ known: noise(40, 20, 8), unknown: noise(40, 20, 8, 3) }, O);
  assert.ok(wide.threshold > 2 && wide.threshold <= 10, String(wide.threshold));
});

test('fail closed: a run too noisy to decide is never "similar", even with equal medians', () => {
  const r = judge({ known: noise(10, 20, 60), unknown: noise(10, 20, 60, 3) }, O);
  assert.equal(r.noisy, true);
  assert.equal(r.similar, false);
});
