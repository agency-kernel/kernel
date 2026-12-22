// G47: a ranked list's positions live in the runtime (runtime/src/rank.ts), shared by the web and native tables.
export { podiumOf, rankField, ranks } from '@s4/runtime';

/** G-RESP-2: the order in which a list's columns give way when it is wider than its frame: indexes of the columns
 *  with a `priority`, the highest number first, a tie the later column first. Columns without one never hide. */
export function hideOrder(cols: readonly unknown[]): number[] {
  const prio = (c: unknown) => (c && typeof c === 'object' && typeof (c as { priority?: unknown }).priority === 'number' ? (c as { priority: number }).priority : null);
  return cols
    .map((c, i) => ({ i, p: prio(c) }))
    .filter((x): x is { i: number; p: number } => x.p !== null)
    .sort((a, b) => b.p - a.p || b.i - a.i)
    .map((x) => x.i);
}

const CARD_CLASSES = ['compact', 'medium', 'expanded'] as const;
/** G-RESP-2: whether a `collapse: cards` list shows cards at this size class: at `collapse_at` (default compact) and
 *  every narrower class; never without `collapse: cards`. */
export function cardsAt(collapse: unknown, collapseAt: unknown, size: string): boolean {
  if (collapse !== 'cards') return false;
  const upTo = CARD_CLASSES.indexOf((collapseAt ?? 'compact') as (typeof CARD_CLASSES)[number]);
  const at = CARD_CLASSES.indexOf(size as (typeof CARD_CLASSES)[number]);
  return at >= 0 && at <= Math.max(upTo, 0);
}
