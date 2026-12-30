// `order@1` logic, shared by the web and native renderers and the unit tests: rows as items (id, label, order), a
// move, and the writes a move needs: the fewest rows whose order value changes (one when a gap is free between the new
// neighbours, else a renumbering of which only the changed rows are written). No I/O here.

export type OrderFields = { label: string; order?: string };
export type Item = { id: string; label: string; order: number; version?: number };
export type Change = { id: string; order: number; version?: number };

/** The values an order may take: the order field's declared `min` and `max` (entity metadata), else these. */
export type Range = { min: number; max: number };
export const DEFAULT_RANGE: Range = { min: 0, max: 2_147_483_647 };
/** The gap left between renumbered rows, so that later moves usually write one row. */
export const ORDER_STEP = 10;

/** The range of the order field from its metadata rules (each bound falls back on its own). */
export function rangeOf(rules: { min?: number | null; max?: number | null } | undefined): Range {
  return { min: Number.isInteger(rules?.min) ? rules!.min! : DEFAULT_RANGE.min, max: Number.isInteger(rules?.max) ? rules!.max! : DEFAULT_RANGE.max };
}

export const orderField = (f: OrderFields) => f.order ?? 'sort_order';

/** Rows with a string id and an integer order, sorted by order (ties keep the list's own order). Others are left out. */
export function itemsOf(rows: Record<string, unknown>[], f: OrderFields): Item[] {
  const field = orderField(f);
  return rows
    .map((r, i) => ({ r, i }))
    .filter(({ r }) => typeof r.id === 'string' && Number.isInteger(r[field]))
    .sort((a, b) => (a.r[field] as number) - (b.r[field] as number) || a.i - b.i)
    .map(({ r }) => ({
      id: r.id as string,
      label: r[f.label] == null ? '' : String(r[f.label]),
      order: r[field] as number,
      ...(Number.isInteger(r.version) ? { version: r.version as number } : {}),
    }));
}

/** The list with the item at `from` moved to `to` (indexes clamped); the same array when nothing moves. */
export function move<T>(list: T[], from: number, to: number): T[] {
  const t = Math.max(0, Math.min(list.length - 1, to));
  if (from === t || from < 0 || from >= list.length) return list;
  const out = list.slice();
  const [x] = out.splice(from, 1);
  out.splice(t, 0, x);
  return out;
}

const increasing = (xs: number[]) => xs.every((x, i) => i === 0 || xs[i - 1] < x);

/**
 * The writes that make `after` (the list in its new order, items still holding their old values) strictly increasing:
 * only `moved` takes a new value when one fits between its new neighbours, else the list is renumbered by
 * `ORDER_STEP` (or the widest step that fits in `range`) and only the rows whose value changes are returned. Null
 * when the list cannot fit in the range at all.
 */
export function plan(after: Item[], moved: string, range: Range = DEFAULT_RANGE): Change[] | null {
  const { min, max } = range;
  const i = after.findIndex((x) => x.id === moved);
  const values = after.map((x) => x.order);
  if (increasing(values)) return [];
  if (i >= 0) {
    const rest = values.filter((_, k) => k !== i);
    const lo = i > 0 ? values[i - 1] : null;
    const hi = i < values.length - 1 ? values[i + 1] : null;
    let v: number | null = null;
    if (lo === null && hi !== null) v = hi - ORDER_STEP >= min ? hi - ORDER_STEP : hi - 1 >= min ? Math.floor((min + hi) / 2) : null;
    else if (hi === null && lo !== null) v = lo + ORDER_STEP <= max ? lo + ORDER_STEP : lo + 1 <= max ? Math.ceil((lo + max) / 2) : null;
    else if (lo !== null && hi !== null && hi - lo >= 2) v = Math.floor((lo + hi) / 2);
    if (v !== null && increasing(rest)) return [change(after[i], v)];
  }
  const step = Math.min(ORDER_STEP, Math.floor((max - min) / after.length));
  if (step < 1) return null;
  return after.flatMap((x, k) => {
    const v = min + (k + 1) * step;
    return v === x.order ? [] : [change(x, v)];
  });
}

const change = (x: Item, order: number): Change => ({ id: x.id, order, ...(x.version !== undefined ? { version: x.version } : {}) });

/** The list with what a move wrote in its rows: the next move starts from it, before the list is read again. */
export function written(list: Item[], changes: Change[]): Item[] {
  return list.map((x) => ({ ...x, ...changes.find((c) => c.id === x.id) }));
}

/** The update body of one change: the order field and, when the row carried one, its version (optimistic check). */
export function editBody(f: OrderFields, c: Change): Record<string, unknown> {
  return { [orderField(f)]: c.order, ...(c.version !== undefined ? { version: c.version } : {}) };
}
