// k-filter-ui (ADR 039): the filters an agency chose for a filter block, as the reader is served them with the live
// screen changes (`filters` of `/v1/screens/{entity}/live`), turned into the block's own fields. They replace the
// block's fields for that agency: a block with no entry keeps its own, one with no items shows none. The server has
// already cut them to the reader's role, device and rights; the renderer only draws them.

/** The choices a served filter shows: every value, those in use in the rows the reader sees, or these, in this order. */
export type ServedValues = 'all' | 'in_use' | { pick: string[] };
/** One filter as served: the document's own item, less who it is for, with its label in the reader's language and,
 *  for a field of a linked record, the entity whose metadata describes it. */
export type ServedFilter = {
  id: string;
  field: string;
  look: string;
  op: string;
  values?: ServedValues;
  place?: 'shown' | 'more';
  label?: string;
  entity?: string | null;
  default?: unknown;
  locked?: boolean;
  /** The id of the filter of the same block whose value narrows this one's choices (ADR 039 decision 7). */
  parent?: string;
};
/** The filters of one block of a page. */
export type ServedBlock = { page: string; node: string; items: ServedFilter[] };

/** How a served filter is drawn by the panel: one of its kinds, from what the filter sends. A look this renderer
 *  does not know falls back to a list of values or to text, by its operator (ADR 039 consequences); a filter it
 *  cannot draw at all is left out. */
export function kindOfServed(look: string, op: string): string | null {
  if (look === 'dates') return op === 'range' ? 'date_range' : null;
  if (look === 'date_shortcuts') return op === 'relative' ? 'presets' : null;
  if (look === 'yes_no') return op === 'eq' ? 'yes_no' : null;
  // a number range is not drawn yet: left out rather than shown as something it is not
  if (look === 'range') return null;
  if (look === 'text') return op === 'contains' || op === 'eq' ? 'text' : null;
  if (op === 'in' || op === 'contains_any' || op === 'not_in') return 'chips';
  if (op === 'eq') return 'ref';
  if (op === 'contains') return 'text';
  return null;
}

/** The spans a date shortcut offers: the panel's usual three, and its default when it is another (the last 30 days):
 *  a default the buttons cannot show would never apply. */
const SPANS = ['today', 'this_week', 'this_month'];
function spansWith(d: unknown): (string | { span: string; n: number })[] {
  const o = d && typeof d === 'object' && !Array.isArray(d) ? (d as { span?: unknown; n?: unknown }) : null;
  if (!o || typeof o.span !== 'string') return SPANS;
  if (typeof o.n === 'number') return [...SPANS, { span: o.span, n: o.n }];
  return SPANS.includes(o.span) ? SPANS : [...SPANS, o.span];
}

/** A served filter as a panel field. `served` keeps what the panel needs beyond its own field: where its values come
 *  from, and the entity of a linked record's field. */
export type ServedField = {
  field: string;
  kind: string;
  label?: string;
  op?: string;
  options?: string[];
  presets?: (string | { span: string; n: number })[];
  default?: unknown;
  locked?: boolean;
  /** `by`: the field of the filter whose value narrows this one's choices; it is cleared when that value changes. */
  served: { id: string; values: 'all' | 'in_use' | 'pick'; entity?: string; op: string; by?: string };
};

/** The fields of a filter block from its served filters: those shown first, then those under "More filters", each
 *  group in the order served; `more_after` the number shown (none when nothing is under "More filters"). */
export function servedFields(items: readonly ServedFilter[]): { fields: ServedField[]; more_after?: number } {
  const one = (x: ServedFilter): ServedField | null => {
    if (!x || typeof x.field !== 'string' || typeof x.look !== 'string' || typeof x.op !== 'string') return null;
    const kind = kindOfServed(x.look, x.op);
    if (!kind) return null;
    const v = x.values;
    const pick = v && typeof v === 'object' && Array.isArray(v.pick) ? v.pick.map(String) : undefined;
    return {
      field: x.field,
      kind,
      ...(x.label ? { label: x.label } : {}),
      ...(kind === 'text' || x.op === 'not_in' ? { op: x.op } : {}),
      ...(pick?.length ? { options: pick } : {}),
      ...(kind === 'presets' ? { presets: spansWith(x.default) } : {}),
      ...(x.default !== undefined && x.default !== null ? { default: x.default } : {}),
      ...(x.locked ? { locked: true } : {}),
      served: { id: String(x.id), values: pick ? 'pick' : v === 'in_use' ? 'in_use' : 'all', ...(x.entity ? { entity: x.entity } : {}), op: x.op },
    };
  };
  // a filter's parent, by its field: one left out (not drawn, not served) narrows nothing
  const fieldOfId = new Map<string, string>();
  // one filter per field: the panel holds one value a field, so a second (an `in` beside a `not_in`) would share it;
  // where one of them is locked, that one is kept, so what the agency fixed still filters the list
  const seen = new Set<string>();
  const each = (Array.isArray(items) ? items : []).map((x) => ({ x, f: one(x) })).filter((p): p is { x: ServedFilter; f: ServedField } => !!p.f);
  const fixed = new Set(each.filter((p) => p.f.locked).map((p) => p.f.field));
  const all = each.filter((p) => (!fixed.has(p.f.field) || !!p.f.locked) && !seen.has(p.f.field) && !!seen.add(p.f.field));
  for (const p of all) fieldOfId.set(String(p.x.id), p.f.field);
  for (const p of all) {
    const by = typeof p.x.parent === 'string' ? fieldOfId.get(p.x.parent) : undefined;
    if (by && by !== p.f.field) p.f.served.by = by;
  }
  const shown = all.filter((p) => p.x.place !== 'more').map((p) => p.f);
  const more = all.filter((p) => p.x.place === 'more').map((p) => p.f);
  return { fields: [...shown, ...more], ...(more.length && shown.length ? { more_after: shown.length } : {}) };
}
