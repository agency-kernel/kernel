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
export const VALUES = '/v1/records/option_value';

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

/** Changes a value's wording at the version the page read (a stale version is refused: `record.stale`). */
export async function patchValue(token: string, tenant: string, v: OptionValue, change: Partial<Pick<OptionValue, 'label' | 'labels'>>): Promise<Got<OptionValue>> {
  if (FIXTURES) {
    const s = await store(tenant);
    const cur = s.values.find((x) => x.id === v.id);
    if (!cur) return { state: 'error', message: 'record.not_found' };
    if (cur.version !== v.version) return { state: 'error', message: 'record.stale' };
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
  return call(token, tenant, 'POST', `/v1/commands/option_values/${encodeURIComponent(v.id)}/${command}`, {});
}
