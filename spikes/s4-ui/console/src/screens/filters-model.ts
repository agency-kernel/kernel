// The filters an agency chose (ADR 039): the `filters` member of the screen document, and the server's catalogue of
// every filter a list may take (`GET /v1/filter-catalogue/{entity}`, crates/server/src/filter_catalogue.rs). One entry
// per filter block of a page; its `items`, in order, replace the pack's filters there. No entry: the pack's.
import { entryOf, partialOrder, type Doc, type ElementField } from './model';

export type FilterItem = {
  id: string;
  field: string;
  look: string;
  op: string;
  values?: 'all' | 'in_use' | { pick: string[] };
  place?: 'shown' | 'more';
  labels?: Record<string, string>;
  devices?: string[];
  roles?: string[];
  default?: unknown;
  locked?: boolean;
  parent?: string;
};
export type FilterBlock = { page: string; node: string; items: FilterItem[] };

/** An entry of the catalogue: names only, never a record's value. `refused`: why it cannot be chosen. */
export type Offer = {
  field: string;
  label: string;
  group: 'own' | 'linked' | 'count' | 'lookup' | 'agency';
  through: string | null;
  looks: string[];
  operators: string[];
  internal: boolean;
  declared: boolean;
  used_on: string[];
  refused: 'sensitive' | 'type' | null;
};
export type Catalogue = { entity: string; filters: Offer[] };
/** One value a filter offers (`GET /v1/records/{entity}/values`), with a label for a reference only. */
export type Value = { value: string; label: string | null; count: number };
export type Cost = 'fine' | 'slow' | 'refused' | null;

/** The operators a look can send (kernel ui_overlays/filters.rs `sends`): a publish refuses any other pair. */
const SENDS: Record<string, string[]> = {
  chips: ['eq', 'in', 'not_in', 'contains_any'],
  list: ['eq', 'in', 'not_in', 'contains_any'],
  search: ['eq', 'in', 'not_in', 'contains_any'],
  text: ['contains', 'eq'],
  range: ['range'],
  dates: ['range'],
  date_shortcuts: ['relative'],
  yes_no: ['eq'],
};
// Of those, the one a person expects first: several choices, then one.
const PREFER = ['in', 'contains_any', 'contains', 'range', 'relative', 'eq', 'not_in'];

/** The operators `look` may send on the entry `o`, the expected one first. */
export const opsFor = (o: Offer, look: string): string[] =>
  PREFER.filter((op) => o.operators.includes(op) && (SENDS[look] ?? []).includes(op));

/** A look that offers values to choose: shown with all its values unless some are picked. */
const chooses = (look: string) => (SENDS[look] ?? []).includes('contains_any');

/**
 * The looks of `o` that can send one of its operators and that a publish takes with no values picked: a text of a
 * linked record, a lookup or the agency's own has no list of values but the picked ones (kernel ui_overlays/filters.rs
 * `one`), and picking them is not on this page yet, so such a text is typed in.
 */
export const looksOf = (o: Offer): string[] =>
  o.looks.filter((l) => opsFor(o, l).length > 0 && !(chooses(l) && o.group !== 'own' && o.looks.includes('text')));

/**
 * A new filter on `o`, with its first look and operator. Its id is made once and never reused (ADR 039): the field and
 * the time it was made, new in `taken` too, so a filter removed and added again is another filter.
 */
export function newItem(o: Offer, taken: readonly string[], now = Date.now()): FilterItem | null {
  const look = looksOf(o)[0];
  if (!look || o.refused) return null;
  const base = `f_${o.field.replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '')}`.slice(0, 30);
  let id = '';
  for (let n = now; !id || taken.includes(id); n += 1) id = `${base}_${n.toString(36).slice(-6)}`;
  return { id, field: o.field, look, op: opsFor(o, look)[0] };
}

/** The block's entry in the draft, when the agency chose its filters. */
export const blockOf = (d: Doc, page: string, node: string): FilterBlock | undefined =>
  d.filters?.find((b) => b.page === page && b.node === node);

/** The draft with the block's items set; `null` takes the entry away, so the block shows the pack's filters again. */
export function setItems(d: Doc, page: string, node: string, items: FilterItem[] | null): Doc {
  const others = (d.filters ?? []).filter((b) => !(b.page === page && b.node === node));
  const filters = items ? [...others, { page, node, items }] : others;
  const { filters: _, ...rest } = d;
  return filters.length ? { ...rest, filters } : rest;
}

/** The values a filter on `o` with `look` may show (kernel filters.rs `one`): all, in use (own field). Picked values
 * come later: a look that chooses on a linked text needs them, so it is offered none here. */
export function modesOf(o: Offer, look: string): ('all' | 'in_use')[] {
  if (!chooses(look)) return ['all'];
  const own = o.group === 'own';
  return [...(own || !o.looks.includes('text') ? ['all' as const] : []), ...(own ? ['in_use' as const] : [])];
}

export const many = (op: string) => ['in', 'not_in', 'contains_any'].includes(op);
const one = (op: string) => ['eq', 'contains'].includes(op);
/** The operators whose start values have the same shape: a list or one value (`term` in the kernel); any other, its own. */
export const sameStart = (a: string, b: string) => a === b || ((many(a) || one(a)) && (many(b) || one(b)));
/** `x` with the operator `op`: a start value of another shape goes. */
export const reop = (x: FilterItem, op: string): FilterItem => ({ ...x, op, default: sameStart(x.op, op) ? x.default : undefined });
/** `x` with the look `l`: its first operator, and only the values `l` can still show. */
export function relook(x: FilterItem, o: Offer, l: string): FilterItem {
  const keep = typeof x.values === 'object' ? chooses(l) : (modesOf(o, l) as string[]).includes(x.values ?? 'all');
  return reop({ ...x, look: l, values: keep ? x.values : undefined }, opsFor(o, l)[0]);
}
export const startOf = (x: FilterItem): string[] =>
  Array.isArray(x.default) ? x.default.map(String) : typeof x.default === 'string' ? [x.default] : [];

/** `x` without what a publish refuses: a start value of the wrong shape, a lock with no start value. A shape it does
 * not know (a yes or no, a range, a period) is left as written. */
function tidy(x: FilterItem): FilterItem {
  if (x.values === 'all') delete x.values;
  const d = x.default;
  if (many(x.op) && (Array.isArray(d) || typeof d === 'string')) {
    const start = [...new Set(startOf(x).filter((v) => v.trim()))];
    x.default = start.length ? start : undefined;
  } else if (one(x.op) && Array.isArray(d)) x.default = d.length === 1 ? d[0] : undefined;
  if (one(x.op) && typeof x.default === 'string' && !x.default.trim()) x.default = undefined;
  if (x.default === undefined) delete x.default;
  if (!x.locked || x.default === undefined) delete x.locked;
  return x;
}

/** The item `id` changed by `change`, the empty settings left out, as the server writes them. */
export function setItem(items: FilterItem[], id: string, change: (x: FilterItem) => FilterItem): FilterItem[] {
  return items.map((x) => {
    if (x.id !== id) return x;
    const y = change({ ...x });
    // each value once: a box pressed again before the save's answer would repeat it, which a publish refuses
    for (const k of ['devices', 'roles'] as const) if (y[k]) y[k] = [...new Set(y[k])];
    for (const k of ['devices', 'roles'] as const) if (!y[k]?.length) delete y[k];
    if (y.labels && Object.keys(y.labels).length === 0) delete y.labels;
    if (y.place === 'shown') delete y.place;
    return tidy(y);
  });
}

/**
 * The block's first items: the pack's filters as they show now (`shown`, in their order), each on its catalogue entry,
 * then `add`. A pack filter the catalogue does not offer cannot be copied: it is in `left`, for the page to say.
 */
function seed(shown: readonly ElementField[], offers: readonly Offer[], add: Offer): { items: FilterItem[]; left: string[] } {
  const items: FilterItem[] = [];
  const left: string[] = [];
  for (const f of [...shown.map((s) => s.name), add.field]) {
    const o = offers.find((x) => x.field === f);
    const x = o && !items.some((i) => i.field === f) ? newItem(o, items.map((i) => i.id)) : null;
    if (x) items.push(x);
    else if (f !== add.field) left.push(f);
  }
  return { items, left };
}

/**
 * The draft `d` with a filter on `x` added to the block (`fields`: the pack's filters there), planned on the newest
 * draft: to the block's own filters when it has them (once per field), else the pack's as they show in `d` copied
 * first, so a pack filter taken off or a filter added meanwhile is kept as it is.
 */
export function addTo(d: Doc, page: string, node: string, fields: readonly ElementField[], offers: readonly Offer[], x: Offer): { doc: Doc; left: string[] } {
  const now = blockOf(d, page, node);
  if (now) {
    const i = newItem(x, now.items.map((y) => y.id));
    return { doc: i && !now.items.some((y) => y.field === x.field) ? setItems(d, page, node, [...now.items, i]) : d, left: [] };
  }
  const entry = entryOf(d, page, node);
  const shown = partialOrder(fields, entry?.field_order, (f) => f.name).filter((f) => !entry?.hide_fields?.includes(f.name));
  const got = seed(shown, offers, x);
  return { doc: setItems(d, page, node, got.items), left: got.left };
}

/** Moves `id` one place up (-1) or down (+1). */
export function shift(items: FilterItem[], id: string, by: -1 | 1): FilterItem[] {
  const i = items.findIndex((x) => x.id === id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= items.length) return items;
  const next = [...items];
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}
