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

/** k-user-prefs: the key under which a list's list/cards choice is kept with the person (`list_layout` of `prefs.kept`,
 *  one per page and list: `list_layout.<route>.<list id>`), in the kept keys' alphabet (lower-case letters, digits,
 *  `_`, `-`, `.`); none when the route or the id has nothing of it. */
export function layoutKey(route: string, id: string): string | null {
  const part = (s: string) => s.toLowerCase().replace(/[^a-z0-9_.-]+/g, '_').replace(/^[._-]+|[._-]+$/g, '');
  const r = part(route);
  const i = part(id);
  return r && i ? `list_layout.${r}.${i}` : null;
}

/** The kept list/cards choice of a list (`prefs[key]`), table or cards only; else none. */
export function keptLayout(prefs: Record<string, string> | null | undefined, key: string | null): 'table' | 'cards' | null {
  const v = key ? prefs?.[key] : undefined;
  return v === 'table' || v === 'cards' ? v : null;
}
