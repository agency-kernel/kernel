import { FIXTURES } from '../source';
import type { Got } from './api';
import { PAGE_ROWS } from './pager';

/**
 * The agency's shared lists (ADR 035 decision 8, packs/tutoring/blueprints/option_list.yaml and option_value.yaml):
 * records on the generic records edge, so a change is saved at once, never through the screen draft. Every member
 * reads them; only a manager writes them (`can.create`, `_can.edit`), and the server refuses anyone else.
 *
 * The fixtures build answers from `fixtures/option-lists.json` and keeps changes in the tab's sessionStorage.
 */
export type Labels = Record<string, string>;
export type OptionList = { id: string; code: string; label: string; labels?: Labels | null; description?: string | null; status: string; version: number; _can?: Record<string, boolean> };
export type OptionValue = { id: string; list_id: string; code: string; label: string; labels?: Labels | null; sort_order: number; status: string; version: number; _can?: Record<string, boolean> };
export type Page<R> = { items: R[]; total?: number; can?: { create?: boolean } };

/**
 * The one place the console names the pack's shared lists (debt H4, rows of fitness.console.json): their entity, the
 * values' table, two states and two commands. Nothing the server answers says which entity of a pack holds its shared
 * lists; once a pack declares it, these are read from there.
 */
const LIST_ENTITY = 'option_list';
/** The pack's entity of shared-list values: a field whose choices are its records reads as one of the agency's lists. */
export const VALUE_ENTITY = 'option_value';
const VALUE_TABLE = 'option_values';
export const LIVE = 'active';
export const RETIRED = 'archived';
export const RETIRE = 'archive';
export const RESTORE = 'reactivate';
export type ValueCommand = typeof RETIRE | typeof RESTORE;

export const LISTS = `/v1/records/${LIST_ENTITY}`;
export const VALUES = `/v1/records/${VALUE_ENTITY}`;

/** A value's code from its first wording: lower case letters and digits joined by `_` (the manifest's `code` format). */
export function codeOf(label: string): string {
  return label
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 40)
    .replace(/_+$/, '');
}

/** The next free code: `code`, else `code_2`, `code_3`..., cut so it stays within 40 characters (unique in its list). */
export function freeCode(code: string, taken: readonly string[]): string {
  if (!taken.includes(code)) return code;
  for (let n = 2; ; n++) {
    const end = `_${n}`;
    const c = `${code.slice(0, 40 - end.length).replace(/_+$/, '')}${end}`;
    if (!taken.includes(c)) return c;
  }
}

/** The nearest active value from `from` in the direction `by` (archived values are passed over), or -1. */
export function neighbour(values: readonly OptionValue[], from: number, by: -1 | 1): number {
  for (let i = from + by; i >= 0 && i < values.length; i += by) if (values[i].status === LIVE) return i;
  return -1;
}

/** The writes that move the value at `from` past its nearest active neighbour: the two swap numbers, or, if equal,
 * the active values are numbered 10, 20, 30... anew. An archived value is never written (`lifecycle.read_only`). */
export function reorder(values: readonly OptionValue[], from: number, by: -1 | 1): { id: string; sort_order: number }[] {
  const to = from < 0 ? -1 : neighbour(values, from, by);
  if (to < 0) return [];
  const [a, b] = [values[from], values[to]];
  const active = values.filter((v) => v.status === LIVE);
  if (new Set(active.map((v) => v.sort_order)).size === active.length) return [{ id: a.id, sort_order: b.sort_order }, { id: b.id, sort_order: a.sort_order }];
  const o = active.map((v) => (v === a ? b : v === b ? a : v));
  return o.map((v, i) => ({ id: v.id, sort_order: (i + 1) * 10, was: v.sort_order })).filter((x) => x.sort_order !== x.was).map(({ id, sort_order }) => ({ id, sort_order }));
}

async function call<D>(token: string, tenant: string, method: string, path: string, body?: unknown): Promise<Got<D>> {
  try {
    const headers: Record<string, string> = { authorization: `Bearer ${token}` };
    if (tenant) headers['x-tenant'] = tenant;
    if (body) headers['content-type'] = 'application/json';
    const r = await fetch(path, { method, headers, ...(body ? { body: JSON.stringify(body) } : {}) });
    const j = await r.json().catch(() => null);
    if (!r.ok) return { state: 'error', message: (j as { code?: string } | null)?.code ?? String(r.status) };
    if (j === null || typeof j !== 'object') return { state: 'error', message: String(r.status) };
    return { state: 'ok', data: j as D };
  } catch (e) {
    return { state: 'error', message: e instanceof Error ? e.message : String(e) };
  }
}

/** `rows` rows from `from`: the server caps a read at its own size without a word, so reads go on until they are all
 *  there or the list ends. */
async function readRows<R>(token: string, tenant: string, path: string, from: number, rows: number): Promise<Got<Page<R>>> {
  const items: R[] = [];
  let first: Page<R> | undefined;
  while (items.length < rows) {
    const r = await call<Page<R>>(token, tenant, 'GET', `${path}&limit=${Math.min(READ, rows - items.length)}&offset=${from + items.length}`);
    if (r.state !== 'ok') return r;
    first ??= r.data;
    items.push(...r.data.items);
    if (r.data.items.length === 0 || from + items.length >= (r.data.total ?? Infinity)) break;
  }
  return ok({ ...first!, items, total: first?.total ?? from + items.length });
}
const READ = 200; // the most one read asks for; the server may answer fewer
const MOST = 100_000; // a bound on the values one change reads (`allValues`)
const shown = <R>(items: R[], page: number, more: Omit<Page<R>, 'items' | 'total'>): Got<Page<R>> =>
  ok({ items: items.slice(page * PAGE_ROWS, (page + 1) * PAGE_ROWS), total: items.length, ...more });

// --- the fixtures build: one store per agency in the tab -------------------------------------------------------

type Store = { lists: OptionList[]; values: OptionValue[]; writes: boolean };
const files: Record<string, () => Promise<unknown>> = FIXTURES ? import.meta.glob('./fixtures/option-lists.json', { import: 'default' }) : {};
const storeKey = (tenant: string) => `console.lists.${tenant}`;

async function store(tenant: string): Promise<Store> {
  const saved = sessionStorage.getItem(storeKey(tenant));
  if (saved) return JSON.parse(saved) as Store;
  const f = files['./fixtures/option-lists.json'];
  return f ? ((await f()) as Store) : { lists: [], values: [], writes: true };
}
const keep = (tenant: string, s: Store) => sessionStorage.setItem(storeKey(tenant), JSON.stringify(s));
const can = (s: Store) => ({ edit: s.writes, [RETIRE]: s.writes, [RESTORE]: s.writes });
const ok = <D>(data: D): Got<D> => ({ state: 'ok', data });

// --- what the page calls ----------------------------------------------------------------------------------------

/** One page of the agency's lists, by name. */
export async function loadLists(token: string, tenant: string, page: number): Promise<Got<Page<OptionList>>> {
  if (FIXTURES) {
    const s = await store(tenant);
    return shown([...s.lists].sort((a, b) => a.label.localeCompare(b.label)).map((l) => ({ ...l, _can: can(s) })), page, { can: { create: s.writes } });
  }
  return readRows(token, tenant, `${LISTS}?sort=label`, page * PAGE_ROWS, PAGE_ROWS);
}

const valuesOf = (list: string) => `${VALUES}?f.list_id=${encodeURIComponent(list)}&sort=sort_order`;
const inOrder = (s: Store, list: string) =>
  s.values.filter((v) => v.list_id === list).sort((a, b) => a.sort_order - b.sort_order || a.label.localeCompare(b.label)).map((v) => ({ ...v, _can: can(s) }));

/** One page of a list's values, in their order. */
export async function loadValues(token: string, tenant: string, list: string, page: number): Promise<Got<Page<OptionValue>>> {
  if (FIXTURES) {
    const s = await store(tenant);
    return shown(inOrder(s, list), page, { can: { create: s.writes } });
  }
  return readRows(token, tenant, valuesOf(list), page * PAGE_ROWS, PAGE_ROWS);
}

/** Every value of a list: only for a change that depends on all of them, a move (the next active value may be on
 *  another page, equal numbers are given anew) and an add (a code of its own, the last place). Never to show them. */
export async function allValues(token: string, tenant: string, list: string): Promise<Got<OptionValue[]>> {
  const r: Got<Page<OptionValue>> = FIXTURES ? ok({ items: inOrder(await store(tenant), list) }) : await readRows(token, tenant, valuesOf(list), 0, MOST);
  return r.state === 'ok' ? ok(r.data.items) : r;
}

export async function createValue(token: string, tenant: string, body: { list_id: string; code: string; label: string; labels?: Labels; sort_order: number }): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    if (s.values.some((v) => v.list_id === body.list_id && v.code === body.code)) return { state: 'error', message: 'record.conflict' };
    const v: OptionValue = { id: crypto.randomUUID(), status: LIVE, version: 1, ...body };
    keep(tenant, { ...s, values: [...s.values, v] });
    return ok(v);
  }
  return call(token, tenant, 'POST', VALUES, body);
}

/** Changes a value's wording or order at the version the page read (a stale version is refused: `record.stale`). */
export async function patchValue(token: string, tenant: string, v: OptionValue, change: Partial<Pick<OptionValue, 'label' | 'labels' | 'sort_order'>>): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    const cur = s.values.find((x) => x.id === v.id);
    if (!cur) return { state: 'error', message: 'record.not_found' };
    if (cur.version !== v.version) return { state: 'error', message: 'record.stale' };
    if (cur.status !== LIVE) return { state: 'error', message: 'lifecycle.read_only' };
    const next = { ...cur, ...change, version: cur.version + 1 };
    keep(tenant, { ...s, values: s.values.map((x) => (x.id === v.id ? next : x)) });
    return ok(next);
  }
  return call(token, tenant, 'PATCH', `${VALUES}/${encodeURIComponent(v.id)}`, { ...change, version: v.version });
}

/** `RETIRE` hides a value from new answers and keeps it where it was chosen; `RESTORE` offers it again. */
export async function valueCommand(token: string, tenant: string, v: OptionValue, command: ValueCommand): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    const status = command === RETIRE ? RETIRED : LIVE;
    const cur = s.values.find((x) => x.id === v.id);
    if (!cur) return { state: 'error', message: 'record.not_found' };
    const next = { ...cur, status, version: cur.version + 1 };
    keep(tenant, { ...s, values: s.values.map((x) => (x.id === v.id ? next : x)) });
    return ok(next);
  }
  // a command answers {dry_run, record, replayed}: the value is its `record`
  const r = await call<{ record: OptionValue }>(token, tenant, 'POST', `/v1/commands/${VALUE_TABLE}/${encodeURIComponent(v.id)}/${command}`, {});
  return r.state === 'ok' ? ok(r.data.record) : r;
}
