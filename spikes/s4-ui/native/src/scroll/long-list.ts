// A long list on a phone (ds-paging-phone): reading it on from where it ends, and which of its rows are near the
// screen. No React and no platform here: `use-long-list.ts` and `NearRows.tsx` hold the state and draw.
import type { QueryResult, Row } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';

export type Page = QueryResult & { total?: number; more?: boolean };
/** The rows read so far: `end` once the list has no more, `error` when the last read failed (the rows stay, unless the
 *  person may no longer see them), `stale` when the read that failed was of the whole list again. */
export type Rows = { rows: Row[]; total?: number; can: QueryResult['can']; end: boolean; error: ReasonCode | null; stale?: boolean };
export const NONE: Rows = { rows: [], can: {}, end: false, error: null };

const RESTARTS = 3;
/** A read that failed on the way or in the server: it says nothing of what the person may see, so the rows stay. */
export const passing = (e: ReasonCode) => /^(network|internal)\.|\.unavailable$/.test(e.code);

/**
 * Reads a list on until `want` rows are held or it ends, at most `max` rows a read. Each read starts at the last row
 * held: when another row comes first, or the list's total is another, rows were added, removed or moved meanwhile and
 * the offsets no longer say where the list goes on, so it is read again from its start. None is ever kept twice.
 * What offsets cannot tell: as many rows added as removed before the last one held. Those show at the next whole read
 * (a pull, a command, the way back to the list). A list that changes at every read is read on as it comes. A read whose
 * list is no longer the one shown (`wanted`: another filter was set meanwhile) asks for nothing more.
 */
export async function readOn(read: (offset: number, limit: number) => Promise<Page>, held: Rows, want: number, max: number, wanted: () => boolean = () => true): Promise<Rows> {
  let now: Rows = { ...held, error: null, stale: false };
  let restarts = 0;
  while (now.rows.length < want && !now.end && wanted()) {
    const lap = now.rows.length > 0 && max > 1 ? 1 : 0;
    const res = await read(now.rows.length - lap, Math.min(max, want - now.rows.length + lap));
    if (res.error) {
      // refused: what the person may no longer see goes. Else the rows stay, all those held before a new start too
      if (!passing(res.error)) return { ...NONE, error: res.error };
      return { ...(now.rows.length < held.rows.length ? held : now), error: res.error, stale: false };
    }
    const moved = now.rows.length > 0 && ((lap && res.rows[0]?.id !== now.rows.at(-1)!.id) || res.total !== now.total);
    if (moved && restarts < RESTARTS) {
      restarts += 1;
      now = { ...NONE, can: now.can };
      continue;
    }
    const seen = new Set(now.rows.map((r) => r.id));
    const rows = [...now.rows, ...res.rows.filter((r) => !seen.has(r.id))];
    now = { rows, total: res.total, can: res.can, end: rows.length === now.rows.length || res.more === false || (res.total !== undefined && rows.length >= res.total), error: null };
  }
  return now;
}

/** Where each row starts (and, last, where the list ends): its measured height, else the mean of those measured. */
export function rowStarts(ids: readonly string[], heights: ReadonlyMap<string, number>, gap: number, guess = 120): number[] {
  let sum = 0;
  for (const h of heights.values()) sum += h;
  const mean = heights.size ? sum / heights.size : guess;
  const starts = [0];
  for (const id of ids) starts.push(starts[starts.length - 1] + (heights.get(id) ?? mean) + gap);
  return starts;
}

/** The rows between two places of the list: from the first that ends after `from` to the last that starts before `to`. */
export function rowsBetween(starts: readonly number[], from: number, to: number): [number, number] {
  const n = starts.length - 1;
  const after = (y: number) => {
    let lo = 0;
    let hi = n;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (starts[mid + 1] > y) hi = mid;
      else lo = mid + 1;
    }
    return lo;
  };
  const first = Math.min(after(from), Math.max(0, n - 1));
  return [first, Math.min(n, Math.max(first, after(to)) + 1)];
}

/** The parts of a layout node drawn one under the other; the tabs of a page, or panes side by side, are apart. A
 *  repeated part has its next one under it. */
const columns = (n: any): any[][] =>
  n.type === 'tabs' ? n.tabs.map((t: any) => t.children) : n.type === 'split' ? (n.collapse === 'stack' ? [[...n.primary, ...n.secondary]] : [n.primary, n.secondary]) : n.type === 'repeat' ? [[n.template, n.template]] : [n.children ?? []];
/** Whether `id` is the last thing of `n`; undefined when it is not in it. A drawer is a page of its own. */
function lastIn(n: any, id: string): boolean | undefined {
  if (n.type === 'block') return n.id === id || undefined;
  for (const nodes of columns(n)) {
    const drawn = nodes.filter((c) => !c.drawer);
    for (const [i, c] of drawn.entries()) {
      const last = lastIn(c, id);
      if (last !== undefined) return last && i === drawn.length - 1;
    }
  }
  return undefined;
}
/** Whether nothing stands under a list on its page, its tab or its drawer. Only then does it read on by itself: a list
 *  that grows as its reader nears the end would push what stands under it away, for ever. */
export function endsPage(root: unknown, id: string): boolean {
  const pages: any[] = [root];
  for (const p of pages) {
    const last = p && lastIn(p, id);
    if (last !== undefined) return !!last;
    const visit = (n: any) => columns(n).flat().forEach((c) => (c.drawer ? pages.push(c) : c.type !== 'block' && visit(c)));
    if (p) visit(p);
  }
  return false;
}
