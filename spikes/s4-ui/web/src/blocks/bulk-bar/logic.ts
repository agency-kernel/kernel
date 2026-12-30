// `bulk-bar@1` logic shared by both renderers and by the table's selection column (hookup in records-blocks.tsx from
// 6 Dec): the selection as page state, the items one action sends, and the summary of a job's results.
import { rowsKey, BULK_MAX_ITEMS, selectionKey, versionsKey } from '@s4/schema';
import { formatValue, interpolate, type BulkItem, type BulkJob, type FormatOptions } from '@s4/runtime';
import type { CallInput } from '@s4/schema';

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
export function summary(job: BulkJob): { ok: number; refused: { id: string; code: string; params: Record<string, string> }[]; skipped: { id: string; at: string[] }[]; pending: number } {
  const refused = job.results.filter((r) => r.outcome === 'refused').map((r) => ({ id: String(r.id ?? r.item), code: r.code ?? 'bulk.refused', params: r.params ?? {} }));
  const ok = job.results.filter((r) => r.outcome === 'ok').length;
  // G-PCW-33: a row done with dates left out (a taken slot) says which; it is no refusal
  const skipped = job.results.filter((r) => r.outcome === 'ok' && r.blocked?.length).map((r) => ({ id: String(r.id ?? r.item), at: r.blocked!.map((b) => b.starts_at) }));
  return { ok, refused, skipped, pending: Math.max(0, job.total - job.results.length) };
}

/** A call action's answer (`{ results: [{ item, id, outcome, code, params }] }`, G-PCW-53) as a finished job over
 *  `ids`: what the route did not answer for stays pending, never reads as done. */
/** A left-out entry that names its date. */
const at = (b: any) => typeof b?.starts_at === 'string' && b.starts_at !== '';
export function callJob(ids: string[], call: string, body: unknown): BulkJob {
  const raw: any[] = Array.isArray((body as any)?.results) ? (body as any).results : [];
  const results = raw
    .filter((r) => r?.outcome === 'ok' || r?.outcome === 'refused')
    .map((r) => ({
      item: Number(r.item),
      id: String(r.id),
      outcome: r.outcome,
      ...(r.code ? { code: String(r.code), params: r.params ?? {} } : {}),
      // the dates an ok item left out (G-PCW-33: a taken slot), as the route lists them
      ...(Array.isArray(r.blocked) && r.blocked.some(at) ? { blocked: r.blocked.filter(at).map((b: any) => ({ starts_at: String(b.starts_at) })) } : {}),
    }));
  return { id: '', entity: '', command: call, state: 'done', total: ids.length, processed: results.length, results };
}

/** G-PCW-33: the dates a row's call left out, in the reader's language and the tenant's way of showing a time (its own
 *  zone, and the reader's beside it where the tenant shows both). */
export const leftOutText = (at: readonly string[], locale: string, o: FormatOptions, s: (key: string, fallback: string) => string): string =>
  interpolate(s('bulk.slot_taken', 'Left out, slot taken: {dates}'), { dates: at.map((d) => formatValue(d, 'datetime-short', locale, o)).join(', ') });

/** G-PCW-52: one key per action of a bar, its React key and \`data-command\`: the command, or \`update\`; a second
 *  action of the same command or call (other fixed values, another update) is \`<key>#2\`, and so on. The first keeps the
 *  bare key, so a bar of distinct actions is keyed as before. */
export function actionKeys(actions: readonly { command?: unknown; call?: unknown; update?: unknown }[]): string[] {
  const seen = new Map<string, number>();
  return actions.map((a) => {
    const base = a.update ? 'update' : String(a.call ?? a.command);
    const n = (seen.get(base) ?? 0) + 1;
    seen.set(base, n);
    return n === 1 ? base : `${base}#${n}`;
  });
}

/** G-PCW-51: a picked row as the person saw it, and its name (the table's first cell, or its id). */
export type PickedRow = { row: Record<string, unknown>; name: string };

/** Whether an action of a bar on the page that targets `table` reads its rows (`show_if`): only then are they kept. */
export function bulkRowRules(root: unknown, table: string): boolean {
  let hit = false;
  const visit = (n: any): void => {
    if (!n || typeof n !== 'object' || hit) return;
    if (Array.isArray(n)) return n.forEach(visit);
    if (n.type === 'block' && n.block === 'bulk-bar@1' && n.props?.targets?.includes(table) && (n.props.actions ?? []).some((a: any) => typeof a?.show_if === 'string')) hit = true;
    for (const v of Object.values(n)) if (v && typeof v === 'object') visit(v);
  };
  visit(root);
  return hit;
}

export function rowsOf(state: Record<string, string> | undefined, table: string): Record<string, PickedRow> {
  const raw = state?.[rowsKey(table)];
  if (!raw) return {};
  try {
    const v = JSON.parse(raw);
    return v && typeof v === 'object' && !Array.isArray(v) ? v : {};
  } catch {
    return {};
  }
}

/** The picked rows' snapshots: a row seen on this page is taken as it is now, one picked on another page is kept. */
export function rowsValue(ids: readonly string[], kept: Readonly<Record<string, PickedRow>>, seen: Readonly<Record<string, PickedRow>>): string | null {
  const out = Object.fromEntries(ids.flatMap((id) => (seen[id] ? [[id, seen[id]]] : kept[id] ? [[id, kept[id]]] : [])));
  return Object.keys(out).length ? JSON.stringify(out) : null;
}

/** G-PCW-51: the picked rows an action concerns (its `show_if` holds over the row) and those it leaves out, named.
 *  A row with no snapshot is left out: an action is never sent to a row its rule was not read for. */
export function concerned(
  a: { show_if?: unknown },
  ids: readonly string[],
  rows: Readonly<Record<string, PickedRow>>,
  holds: (expr: string, row: Record<string, unknown>) => boolean,
): { run: string[]; left: { id: string; name: string }[] } {
  if (typeof a.show_if !== 'string') return { run: [...ids], left: [] };
  const run: string[] = [];
  const left: { id: string; name: string }[] = [];
  for (const id of ids) {
    const r = rows[id];
    if (r && holds(a.show_if, r.row)) run.push(id);
    else left.push({ id, name: r?.name || id });
  }
  return { run, left };
}

/** G-PCW-57: the picked rows a list by row depends on, read through the table's own query (the reader's view) by id,
 *  `size` ids a read, each read paged by offset (the server may give fewer a page than asked). Every picked id must come
 *  back, or nothing is offered: a row out of the reader's sight, or gone, would leave its list unread. */
export async function readPicked(
  query: (args: Record<string, string>) => Promise<{ rows: readonly Record<string, unknown>[]; error?: { code: string; params?: Record<string, string> } }>,
  ids: readonly string[],
  size = 50,
): Promise<{ rows: Record<string, unknown>[] } | { error: { code: string; params?: Record<string, string> } }> {
  const out = new Map<string, Record<string, unknown>>();
  try {
    for (let i = 0; i < ids.length; i += size) {
      const part = ids.slice(i, i + size);
      for (let offset = 0; offset < part.length; ) {
        const r = await query({ filter: JSON.stringify({ field: 'id', op: 'in', values: part }), limit: String(part.length), offset: String(offset) });
        if (r.error) return { error: r.error };
        if (!r.rows.length) break;
        for (const row of r.rows) if (part.includes(String(row.id))) out.set(String(row.id), row);
        offset += r.rows.length;
      }
    }
  } catch {
    return { error: { code: 'internal.error' } };
  }
  if (ids.some((id) => !out.has(id))) return { error: { code: 'bulk.rows_unread' } };
  return { rows: ids.map((id) => out.get(id)!) };
}

/** The asked fields whose list depends on `field` (G-PCW-57): a new value for it takes back their choice. */
export const dependentsOf = (asked: readonly { field: string; m?: unknown }[], field: string): string[] =>
  asked.filter((x) => ((x.m as { source?: { depends?: { on?: string }[] } | null } | undefined)?.source?.depends ?? []).some((d) => d.on === field)).map((x) => x.field);

/** `o` without `keys`. */
export const without = <T,>(o: Record<string, T>, keys: readonly string[]): Record<string, T> => Object.fromEntries(Object.entries(o).filter(([k]) => !keys.includes(k)));

/** The values an asked picker's list reads (G-PCW-57): the action's fixed values, then what is already answered (a
 *  value asked in the form wins over each row's); an unanswered one leaves each row's own. */
export const askedValues = (fixed: Record<string, unknown>, answers: Record<string, unknown>): Record<string, unknown> => ({
  ...fixed,
  ...Object.fromEntries(Object.entries(answers).filter(([, v]) => v !== undefined && v !== '' && !(Array.isArray(v) && !v.length))),
});

/** G-PCW-66: what a call action asks, typed from the call's own input (`fixtures/core/calls.yaml`), as a command's is
 *  from its declared input: a day gets a date field, a choice its options, each worded as the route form words them
 *  (`call.<call>.<input>`, `call.<call>.<input>.<option>`). A yes/no is a box that is always answered: a required one
 *  starts at no (`start`), as the route form sends it, and an optional one untouched is left out. The compiler lets a
 *  bar ask only these types (`ui.bulk.call_input_not_asked`). An input the call does not take stays a text. */
export function callAsked(input: CallInput | undefined, call: string, s: (key: string, text: string) => string): { label?: string; type: string; required: boolean; options: { value: string; label: string }[]; start?: boolean } {
  if (!input) return { type: 'text', required: false, options: [] };
  const options = input.type === 'choice' ? (input.options ?? []).map((o) => ({ value: o, label: s(`call.${call}.${input.name}.${o}`, o) })) : [];
  const label = s(`call.${call}.${input.name}`, input.name);
  if (input.type === 'bool') return { label, type: 'bool', required: false, options, ...(input.required ? { start: false } : {}) };
  return { label, type: input.type, required: input.required === true, options };
}

/** What a call action sends of what it asked: a required yes/no left untouched as its start (no), the rest as answered. */
export const callValues = (asked: readonly { field: string; start?: boolean }[], values: Record<string, unknown>): Record<string, unknown> => ({
  ...Object.fromEntries(asked.filter((x) => x.start !== undefined).map((x) => [x.field, x.start])),
  ...values,
});
