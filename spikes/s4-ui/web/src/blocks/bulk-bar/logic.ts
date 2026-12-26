// `bulk-bar@1` logic shared by both renderers and by the table's selection column (hookup in records-blocks.tsx from
// 6 Dec): the selection as page state, the items one action sends, and the summary of a job's results.
import { BULK_MAX_ITEMS, selectionKey, versionsKey } from '@s4/schema';
import type { BulkItem, BulkJob } from '@s4/runtime';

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

/** The version of each picked row as the person saw it (page state `selection_versions:<table>`); anything else is
 * none. */
export function versionsOf(state: Record<string, string> | undefined, table: string): Record<string, number> {
  try {
    const v = JSON.parse(state?.[versionsKey(table)] ?? '{}');
    return v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).filter((e): e is [string, number] => Number.isInteger(e[1]))) : {};
  } catch {
    return {};
  }
}

/** The versions kept for a selection: the picked rows' only, those just seen on the page as they are now. */
export function versionsValue(ids: readonly string[], kept: Readonly<Record<string, number>>, seen: Readonly<Record<string, number>>): string | null {
  const out = Object.fromEntries(ids.flatMap((id) => (seen[id] ?? kept[id]) === undefined ? [] : [[id, seen[id] ?? kept[id]]]));
  return Object.keys(out).length ? JSON.stringify(out) : null;
}

/** An action's fixed values as sent: `{ today: true }` is the day it runs in the agency's zone. */
export function fixedValues(values: Readonly<Record<string, unknown>> | undefined, today: string): Record<string, unknown> {
  return Object.fromEntries(Object.entries(values ?? {}).map(([k, v]) => [k, v && typeof v === 'object' && (v as any).today === true ? today : v]));
}

/** The items of one action, or null when there are more than one job may carry. */
export const itemsOf = (ids: readonly string[]) => (ids.length > BULK_MAX_ITEMS ? null : ids.map((id) => ({ id })));

/** What an action sends: the same values on every item, as a command's inputs or as an update's fields with the
 * version of the row as picked. Null when there are more than one job may carry; `missing` names a picked row whose
 * version is not known (an update sends none without it: the server would refuse it as stale or unversioned). */
export function actionItems(
  ids: readonly string[],
  a: { update?: boolean },
  values: Readonly<Record<string, unknown>>,
  versions: Readonly<Record<string, number>>,
): BulkItem[] | null | { missing: string } {
  if (ids.length > BULK_MAX_ITEMS) return null;
  const set = Object.keys(values).length > 0;
  if (!a.update) return ids.map((id) => (set ? { id, inputs: { ...values } } : { id }));
  const missing = ids.find((id) => versions[id] === undefined);
  if (missing) return { missing };
  return ids.map((id) => ({ id, fields: { ...values, version: versions[id] } }));
}

/** Results by outcome; refused ones with their id and reason, in submission order. */
export function summary(job: BulkJob): { ok: number; refused: { id: string; code: string; params: Record<string, string> }[]; pending: number } {
  const refused = job.results.filter((r) => r.outcome === 'refused').map((r) => ({ id: String(r.id ?? r.item), code: r.code ?? 'bulk.refused', params: r.params ?? {} }));
  const ok = job.results.filter((r) => r.outcome === 'ok').length;
  return { ok, refused, pending: Math.max(0, job.total - job.results.length) };
}
