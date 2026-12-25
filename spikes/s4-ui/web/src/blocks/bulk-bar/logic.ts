// `bulk-bar@1` logic shared by both renderers and by the table's selection column (hookup in records-blocks.tsx from
// 6 Dec): the selection as page state, the items one action sends, and the summary of a job's results.
import { BULK_MAX_ITEMS, selectionKey } from '@s4/schema';
import type { BulkJob } from '@s4/runtime';

/** The selected ids from page state (a JSON list of strings); anything else is no selection. */
export function selectionOf(state: Record<string, string> | undefined, table: string): string[] {
  try {
    const v = JSON.parse(state?.[selectionKey(table)] ?? '[]');
    return Array.isArray(v) ? [...new Set(v.filter((x): x is string => typeof x === 'string' && x !== ''))] : [];
  } catch {
    return [];
  }
}

/** The page state value of a selection (null when empty, so the key goes away). */
export const selectionValue = (ids: readonly string[]) => (ids.length ? JSON.stringify([...new Set(ids)]) : null);

/** Toggles one id (the table's row checkbox) or all of a page's ids (its header checkbox). */
export function toggle(ids: readonly string[], id: string, on: boolean): string[] {
  return on ? [...new Set([...ids, id])] : ids.filter((x) => x !== id);
}
export function toggleAll(ids: readonly string[], page: readonly string[], on: boolean): string[] {
  return on ? [...new Set([...ids, ...page])] : ids.filter((x) => !page.includes(x));
}

/** Whether a `bulk-bar@1` on the page targets this table: the table then draws its selection column (G-PCW-5). */
export function bulkTargeted(root: unknown, table: string): boolean {
  let hit = false;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object' || hit) return;
    if (n.type === 'block' && n.block === 'bulk-bar@1' && n.props?.targets?.includes(table)) hit = true;
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return hit;
}

/** What a selection was picked under: the list's search and filters, never its page or sort. When it changes, rows
 * picked before may be out of sight, and a bulk action would reach rows the reader no longer sees: the selection is
 * cleared then (rev8 #432 SHOULD 1). */
export function selectionScope(q: string, filter: string, filters: Readonly<Record<string, string>>): string {
  const set = Object.entries(filters).filter(([, v]) => v).sort(([a], [b]) => a.localeCompare(b));
  return JSON.stringify([q.trim(), filter, set]);
}

/** The header checkbox of a page of rows: all of them selected, some, or none. */
export function pageState(ids: readonly string[], page: readonly string[]): 'all' | 'some' | 'none' {
  const n = page.filter((x) => ids.includes(x)).length;
  return n === 0 ? 'none' : n === page.length ? 'all' : 'some';
}

/** The items of one action, or null when there are more than one job may carry. */
export const itemsOf = (ids: readonly string[]) => (ids.length > BULK_MAX_ITEMS ? null : ids.map((id) => ({ id })));

/** Results by outcome; refused ones with their id and reason, in submission order. */
export function summary(job: BulkJob): { ok: number; refused: { id: string; code: string; params: Record<string, string> }[]; pending: number } {
  const refused = job.results.filter((r) => r.outcome === 'refused').map((r) => ({ id: String(r.id ?? r.item), code: r.code ?? 'bulk.refused', params: r.params ?? {} }));
  const ok = job.results.filter((r) => r.outcome === 'ok').length;
  return { ok, refused, pending: Math.max(0, job.total - job.results.length) };
}
