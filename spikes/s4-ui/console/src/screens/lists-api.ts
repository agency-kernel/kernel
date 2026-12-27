import { FIXTURES } from '../source';
import type { Got } from './api';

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

export const LISTS = '/v1/records/option_list';
/** The pack's entity of shared-list values: a field whose choices are its records reads as one of the agency's lists. */
export const VALUE_ENTITY = 'option_value';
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
  for (let i = from + by; i >= 0 && i < values.length; i += by) if (values[i].status === 'active') return i;
  return -1;
}

/** The writes that move the value at `from` past its nearest active neighbour: the two swap numbers, or, if equal,
 * the active values are numbered 10, 20, 30... anew. An archived value is never written (`lifecycle.read_only`). */
export function reorder(values: readonly OptionValue[], from: number, by: -1 | 1): { id: string; sort_order: number }[] {
  const to = from < 0 ? -1 : neighbour(values, from, by);
  if (to < 0) return [];
  const [a, b] = [values[from], values[to]];
  const active = values.filter((v) => v.status === 'active');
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

/** Every page of a read: the server caps a page at its own size without a word, so reads go on at `offset` to `total`. */
async function readAll<R>(token: string, tenant: string, path: string): Promise<Got<Page<R>>> {
  const items: R[] = [];
  let first: Page<R> | undefined;
  for (let page = 0; page < MAX_PAGES; page++) {
    const r = await call<Page<R>>(token, tenant, 'GET', `${path}&limit=${PAGE}&offset=${items.length}`);
    if (r.state !== 'ok') return r;
    first ??= r.data;
    items.push(...r.data.items);
    if (r.data.items.length === 0 || items.length >= (r.data.total ?? Infinity)) break;
  }
  return ok({ ...first!, items, total: first?.total ?? items.length });
}
const PAGE = 200; // what one read asks for; the server may answer fewer
const MAX_PAGES = 500; // a bound on the pages of one read

// --- the fixtures build: one store per agency in the tab -------------------------------------------------------

type Store = { lists: OptionList[]; values: OptionValue[]; manager: boolean };
const files: Record<string, () => Promise<unknown>> = FIXTURES ? import.meta.glob('./fixtures/option-lists.json', { import: 'default' }) : {};
const storeKey = (tenant: string) => `console.lists.${tenant}`;

async function store(tenant: string): Promise<Store> {
  const saved = sessionStorage.getItem(storeKey(tenant));
  if (saved) return JSON.parse(saved) as Store;
  const f = files['./fixtures/option-lists.json'];
  return f ? ((await f()) as Store) : { lists: [], values: [], manager: true };
}
const keep = (tenant: string, s: Store) => sessionStorage.setItem(storeKey(tenant), JSON.stringify(s));
const can = (s: Store) => ({ edit: s.manager, archive: s.manager, reactivate: s.manager });
const ok = <D>(data: D): Got<D> => ({ state: 'ok', data });

// --- what the page calls ----------------------------------------------------------------------------------------

export async function loadLists(token: string, tenant: string): Promise<Got<Page<OptionList>>> {
  if (FIXTURES) {
    const s = await store(tenant);
    return ok({ items: [...s.lists].sort((a, b) => a.label.localeCompare(b.label)).map((l) => ({ ...l, _can: can(s) })), total: s.lists.length, can: { create: s.manager } });
  }
  return readAll(token, tenant, `${LISTS}?sort=label`);
}

export async function loadValues(token: string, tenant: string, list: string): Promise<Got<Page<OptionValue>>> {
  if (FIXTURES) {
    const s = await store(tenant);
    const items = s.values.filter((v) => v.list_id === list).sort((a, b) => a.sort_order - b.sort_order || a.label.localeCompare(b.label));
    return ok({ items: items.map((v) => ({ ...v, _can: can(s) })), total: items.length, can: { create: s.manager } });
  }
  return readAll(token, tenant, `${VALUES}?f.list_id=${encodeURIComponent(list)}&sort=sort_order`);
}

export async function createValue(token: string, tenant: string, body: { list_id: string; code: string; label: string; labels?: Labels; sort_order: number }): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    if (s.values.some((v) => v.list_id === body.list_id && v.code === body.code)) return { state: 'error', message: 'record.conflict' };
    const v: OptionValue = { id: crypto.randomUUID(), status: 'active', version: 1, ...body };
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
    if (cur.status !== 'active') return { state: 'error', message: 'lifecycle.read_only' };
    const next = { ...cur, ...change, version: cur.version + 1 };
    keep(tenant, { ...s, values: s.values.map((x) => (x.id === v.id ? next : x)) });
    return ok(next);
  }
  return call(token, tenant, 'PATCH', `${VALUES}/${encodeURIComponent(v.id)}`, { ...change, version: v.version });
}

/** `archive` hides a value from new answers and keeps it where it was chosen; `reactivate` offers it again. */
export async function valueCommand(token: string, tenant: string, v: OptionValue, command: 'archive' | 'reactivate'): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    const status = command === 'archive' ? 'archived' : 'active';
    const cur = s.values.find((x) => x.id === v.id);
    if (!cur) return { state: 'error', message: 'record.not_found' };
    const next = { ...cur, status, version: cur.version + 1 };
    keep(tenant, { ...s, values: s.values.map((x) => (x.id === v.id ? next : x)) });
    return ok(next);
  }
  // a command answers {dry_run, record, replayed}: the value is its `record`
  const r = await call<{ record: OptionValue }>(token, tenant, 'POST', `/v1/commands/option_values/${encodeURIComponent(v.id)}/${command}`, {});
  return r.state === 'ok' ? ok(r.data.record) : r;
}
