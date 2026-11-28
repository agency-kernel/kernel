// Timing comparison for the no-enumeration tests: is a known account's answer as fast as an unknown one's?
//
// A fixed threshold on two medians flakes: the noise of a median depends on the run (machine load, Zitadel's caches),
// so a threshold tight enough to catch a leak is sometimes crossed by noise alone. Here the threshold comes from the
// spread measured in this run: `z` standard errors of the difference of the two medians. Samples are interleaved
// with the order alternating per pair, so drift and order effects fall on both sides alike.
//
// Fail closed: if the run is so noisy that the threshold would exceed `maxThreshold` (chosen below the smallest leak
// measured without the protection), more pairs are taken; if it stays too noisy, the result is `noisy` and the test
// fails instead of passing with a threshold that a leak could hide under.
export type Side = 'known' | 'unknown';
export type TimingOpts = {
  pairs: number;          // interleaved pairs per round
  rounds: number;         // at most this many rounds while the run is too noisy
  warmup: number;         // pairs taken first and discarded (caches, and the login's own timing samples)
  z: number;              // standard errors the gap may reach
  minThreshold: number;   // ms: never require agreement closer than this
  maxThreshold: number;   // ms: above this the run is too noisy to decide (fail closed)
};
export type TimingResult = {
  samples: Record<Side, number[]>;
  median: Record<Side, number>;
  spread: Record<Side, number>;   // robust standard deviation (1.4826 × MAD), ms
  gap: number;                    // |median known − median unknown|, ms
  threshold: number;              // ms
  noisy: boolean;
  similar: boolean;               // gap < threshold and not noisy
};

export const median = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};
export const robustSd = (xs: number[]) => {
  const m = median(xs);
  return 1.4826 * median(xs.map((x) => Math.abs(x - m)));
};

// Pure part (unit-tested): threshold and verdict from the samples.
export function judge(samples: Record<Side, number[]>, o: Pick<TimingOpts, 'z' | 'minThreshold' | 'maxThreshold'>): TimingResult {
  const med = { known: median(samples.known), unknown: median(samples.unknown) };
  const spread = { known: robustSd(samples.known), unknown: robustSd(samples.unknown) };
  // Standard error of a median ≈ 1.2533 σ / √n; of the difference of two independent medians, the root of the sum.
  const se = 1.2533 * Math.sqrt(spread.known ** 2 / samples.known.length + spread.unknown ** 2 / samples.unknown.length);
  const threshold = Math.max(o.minThreshold, o.z * se);
  const gap = Math.abs(med.known - med.unknown);
  const noisy = threshold > o.maxThreshold;
  return { samples, median: med, spread, gap, threshold, noisy, similar: !noisy && gap < threshold };
}

export async function compareTiming(measure: (side: Side, i: number) => Promise<number>, o: TimingOpts): Promise<TimingResult> {
  let i = 0;
  const pair = async (into?: Record<Side, number[]>) => {
    const order: Side[] = i % 2 ? ['unknown', 'known'] : ['known', 'unknown'];
    for (const side of order) { const ms = await measure(side, i); into?.[side].push(ms); }
    i++;
  };
  for (let w = 0; w < o.warmup; w++) await pair();
  const samples: Record<Side, number[]> = { known: [], unknown: [] };
  let r!: TimingResult;
  for (let round = 0; round < o.rounds; round++) {
    for (let p = 0; p < o.pairs; p++) await pair(samples);
    r = judge(samples, o);
    if (!r.noisy) break;
  }
  return r;
}

export const describe = (label: string, r: TimingResult) =>
  `${label} known ${r.median.known.toFixed(0)} ms vs unknown ${r.median.unknown.toFixed(0)} ms ` +
  `(gap ${r.gap.toFixed(1)} ms, threshold ${r.threshold.toFixed(1)} ms from spread ${r.spread.known.toFixed(1)}/${r.spread.unknown.toFixed(1)} ms over ${r.samples.known.length} pairs)`;
