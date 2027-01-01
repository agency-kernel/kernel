// `filter-panel@1` logic shared by the web and native renderers: a field's widget value ↔ one term of the records
// API's filter (docs/filters.md), the whole panel ↔ an AND of terms, and which widgets a field may show (the operator
// its kind emits must be one the server serves for the field; anything else renders nothing).
import { FILTER_PANEL_KINDS, FILTER_PANEL_OP, type FilterPanelKind } from '@s4/schema';
import type { EntityMeta, FieldMeta, FilterNode, Term, ValueInUse } from '@s4/runtime';

export type Preset = string | { span: string; n: number };
/** A named range of a number (G-PCW-19): `from` inclusive, `to` exclusive, as the records API's `range`. */
export type NumberRange = { label: string; from?: number; to?: number };
export type PanelField = { field: string; kind: string; label?: string; query?: string; value?: string; option_label?: string; presets?: Preset[]; op?: string; options?: string[]; ranges?: NumberRange[]; default?: unknown; locked?: boolean; served?: ServedOf };
/** k-filter-ui (ADR 039): what a filter the agency chose needs beyond a page's own field: where its values come from,
 *  the entity whose metadata describes a linked record's field, and the operator it sends. */
/** `by`: the field of the filter whose value narrows this one's choices (a linked filter, ADR 039 decision 7). */
export type ServedOf = { id: string; values: 'all' | 'in_use' | 'pick'; entity?: string; op: string; by?: string };
/** The panel's own props the renderers read besides `fields` (`more_after`: fields from this index on fold behind
 * "More filters"; absent: every field shows, as before). */
export type PanelProps = { fields?: PanelField[]; more_after?: number };
/** What a widget holds, as its inputs hold it (strings): chip values, a date range (inclusive days), a preset key, a
 * value; `present` is a yes/no over a reference ("has one"), kept apart so a picker on the same field does not read it. */
export type PanelValue = { values?: string[]; from?: string; to?: string; preset?: string; value?: string; present?: string; range?: string };

/** The key a yes/no widget keeps its answer under, by the field's shape. */
export const yesNoKey = (t: string): 'present' | 'value' => (points(t) ? 'present' : 'value');

/** A field's next value when one of its widgets changes: the widget's own value replaces the others' (as before),
 * except a presence answer, which another widget on the same field leaves as it is. */
export function assign(prev: PanelValue | undefined, next: PanelValue): PanelValue {
  return prev?.present !== undefined && !('present' in next) ? { ...next, present: prev.present } : next;
}
export type PanelState = Record<string, PanelValue>;

export const DEFAULT_PRESETS: Preset[] = ['today', 'this_week', 'this_month'];
export const presetKey = (p: Preset): string => (typeof p === 'string' ? p : `${p.span}:${p.n}`);
const isKind = (k: string): k is FilterPanelKind => (FILTER_PANEL_KINDS as readonly string[]).includes(k);
/** A text widget's operator: `eq` when configured, else `contains` (G-PCA-17). */
export const textOp = (op: string | undefined): 'contains' | 'eq' => (op === 'eq' ? 'eq' : 'contains');
/** G-PCW-49: a text widget's hint says what its operator does with the words: found anywhere, or the whole value. */
export const textHint = (op: string | undefined): readonly [key: string, fallback: string] =>
  textOp(op) === 'eq' ? ['filter.panel.text_exact', 'Equal to…'] : ['filter.panel.text', 'Contains…'];

/** The shape a widget reads from a field: `ref` for a reference, `refs` for a list of them, `many` for a multi-select (G-PCL-23: matched by any
 * of its values), else the field's type. Terms are built from it, so the renderers pass it as the field's type. */
export function wireType(fm: (Pick<FieldMeta, 'type' | 'ref'> & { rules?: Pick<FieldMeta['rules'], 'multiple'> }) | undefined): string {
  if (!fm) return 'text';
  if (fm.ref) return fm.rules?.multiple ? 'refs' : 'ref';
  if (fm.rules?.multiple) return 'many';
  return fm.type;
}

/** A shape whose field holds several values: a row matches when it holds one of those chosen. */
const several = (t: string): boolean => t === 'many' || t === 'refs';
/** A shape that points at records, one or several: a yes or no over it asks whether it holds any. */
const points = (t: string): boolean => t === 'ref' || t === 'refs';

/** The field shapes each kind fits (a kind on another shape renders nothing). */
const FITS: Record<FilterPanelKind, (t: string) => boolean> = {
  chips: (t) => t !== 'bool' && t !== 'date' && t !== 'timestamp',
  date_range: (t) => t === 'date' || t === 'timestamp',
  presets: (t) => t === 'date' || t === 'timestamp',
  ref: (t) => t !== 'bool' && t !== 'date' && t !== 'timestamp',
  // a boolean, or "has a related record" over a reference (yes: is set, no: is empty)
  yes_no: (t) => t === 'bool' || points(t),
  // G-PCA-17: typed text over a plain field (the server serves `contains` on searchable text only)
  text: (t) => t !== 'bool' && t !== 'date' && t !== 'timestamp' && !points(t),
  // G-PCW-19: named ranges of a number (a stored int or decimal, a count)
  ranges: (t) => t === 'int' || t === 'decimal',
  // the values in use: a text, a closed list, a reference (its records' names), or a field that holds several
  values: (t) => t === 'text' || t === 'ref' || t === 'refs' || t === 'many',
};

/** The operators a kind emits over a field shape: the kind's one operator, except yes/no over a reference
 * (`is_not_empty` for yes, `is_empty` for no), chips over a multi-select and values of a field that holds several
 * (`contains_any`). */
export function opsOf(kind: FilterPanelKind, t: string, op?: string): string[] {
  if (kind === 'yes_no' && points(t)) return ['is_not_empty', 'is_empty'];
  // a served filter that leaves values out (ADR 039: `not_in`), on a field with a single value
  if (kind === 'chips' && op === 'not_in') return several(t) ? [] : ['not_in'];
  if (kind === 'chips' && t === 'many') return ['contains_any'];
  if (kind === 'values' && several(t)) return ['contains_any'];
  if (kind === 'text') return [textOp(op)];
  return [FILTER_PANEL_OP[kind]];
}

/** A field the panel may filter on: a stored field, else a read-model column (a computed date, a count) with its own
 * type (G-PCW-23). A column of no known type is no field: no widget can tell what it holds. */
export function fieldOf(meta: EntityMeta | null | undefined, name: string): FieldMeta | undefined {
  const fm = meta?.fields.find((x) => x.name === name);
  if (fm) return fm;
  const c = meta?.read_model?.find((x) => x.name === name);
  if (!c || typeof c.type !== 'string' || !c.type) return undefined;
  return { name: c.name, type: c.type, nullable: true, required: false, label: c.label ?? c.name, rules: {}, options: c.options ?? [] };
}

/** Whether a served filter's choices are read from the server: those in use, or a field with no list of its own (a
 *  reference, a text). A picked set of a field with its own list is that list cut to the picked ones. */
export function readsValues(f: PanelField, fm: FieldMeta | null | undefined, meta: EntityMeta | null, narrowed = false): boolean {
  if (!f.served || (f.kind !== 'chips' && f.kind !== 'ref')) return false;
  // the values route reads a column of the list itself: not a linked record's field, nor one the agency added (its
  // filter is published as a picked set, whose values the panel already holds)
  if (!valuesServed(f.field, meta)) return false;
  // a linked filter's choices are those of the rows its parent's value keeps: the server reads them
  if (f.served.values === 'in_use' || (f.served.by && narrowed)) return true;
  const own = meta?.status_field === fm?.name ? meta?.states : fm?.options;
  return !own?.length;
}

/** Whether the values route answers for this field: a stored column of the list's own entity (docs/filters.md), not a
 *  linked record's field nor a read-model column (`meta`: the list's metadata). */
export const valuesServed = (field: string, meta?: EntityMeta | null): boolean => !field.includes('.') && (!meta || meta.fields.some((x) => x.name === field));

/** The values a widget holds, which its list must show even past the first page of values read. */
export const held = (v: PanelValue | undefined): string[] => (v?.values?.length ? v.values : v?.value ? [v.value] : []);

/** The filter a served filter's values are read with: its picked values only, when it has a picked set. */
export function valuesFilter(f: PanelField, by: Term | null = null): string | null {
  const pick: Term | null = f.served?.values === 'pick' && f.options?.length ? ({ field: f.field, op: 'in', values: f.options } as Term) : null;
  const terms = [pick, by].filter((t): t is Term => !!t);
  if (!terms.length) return null;
  return JSON.stringify(terms.length === 1 ? terms[0] : { and: terms });
}

/** The term of the filter that narrows `f`'s choices, as the panel holds it now; null when it holds nothing. */
export function byTerm(f: PanelField, fields: PanelField[], state: PanelState, typeOf: (field: string) => string): Term | null {
  const by = f.served?.by;
  const p = by ? fields.find((x) => x.field === by) : undefined;
  return p ? termOf(p, state[p.field], typeOf(p.field)) : null;
}

/** `next` with the value of each linked filter cleared whose parent's value changed from `prev`, and of every filter
 *  linked below it, whether or not the ones between hold a value. A locked filter holding its default (`start`) does
 *  not change: it is kept, and what is linked below it is kept too. */
export function clearLinked(fields: PanelField[], prev: PanelState, next: PanelState, typeOf: (field: string) => string, start: PanelState = {}): PanelState {
  const out = { ...next };
  const fixed = (f: PanelField) => !!f.locked && !!start[f.field];
  const term = (f: PanelField, s: PanelState) => JSON.stringify(termOf(f, s[f.field], typeOf(f.field)));
  const moved = fields.filter((f) => !fixed(f) && term(f, prev) !== term(f, out)).map((f) => f.field);
  const reached = new Set(moved);
  for (const queue = [...moved]; queue.length; ) {
    const p = queue.shift()!;
    for (const f of fields) {
      if (f.served?.by !== p || reached.has(f.field) || fixed(f)) continue;
      reached.add(f.field);
      delete out[f.field];
      queue.push(f.field);
    }
  }
  return out;
}

/** Whether a field's widget is shown: a known kind, a field the entity serves, every operator it emits served for
 * the field. */
export function shown(f: PanelField, meta: EntityMeta | null): FieldMeta | null {
  if (!meta || !isKind(f.kind)) return null;
  const fm = fieldOf(meta, servedName(f));
  const t = wireType(fm);
  if (!fm || !FITS[f.kind](t)) return null;
  // a filter the agency chose was checked by the server for this reader: its field and operator (ADR 039 decision 9)
  // a linked record's reference: its values are ids the panel cannot name (not read by the values route)
  if (f.served && points(t) && f.kind !== 'yes_no' && !valuesServed(f.field, meta)) return null;
  if (f.served) return opsOf(f.kind, t, f.op).includes(f.served.op) ? fm : null;
  const ops = meta.list?.operators?.[f.field];
  return ops && opsOf(f.kind, t, f.op).every((op) => ops.includes(op)) ? fm : null;
}

/** The name of a field in the metadata that describes it: a linked record's field (`site_id.region`) by its own name
 *  in that record's metadata. */
export const servedName = (f: PanelField): string => (f.served?.entity && f.field.includes('.') ? f.field.slice(f.field.indexOf('.') + 1) : f.field);

/** The term a served filter's default is written as (ADR 039: the values of a list of choices, one value, or the
 *  bounds of a range or a period). */
function defaultTerm(f: PanelField): Term | null {
  const op = f.served?.op ?? opsOf(f.kind as FilterPanelKind, 'text', f.op)[0];
  const d = f.default;
  if (d === undefined || d === null) return null;
  if (op === 'in' || op === 'contains_any' || op === 'not_in') return Array.isArray(d) && d.length ? ({ field: f.field, op, values: d } as Term) : null;
  if (op === 'eq' || op === 'contains') return typeof d === 'object' ? null : ({ field: f.field, op, value: d } as Term);
  return typeof d === 'object' && !Array.isArray(d) ? ({ ...(d as object), field: f.field, op } as Term) : null;
}

/** What the panel starts with, and returns to on Reset: each field's default, as its widget holds it. A default the
 *  widget cannot show is left out. */
export function startOf(fields: PanelField[]): PanelState {
  const out: PanelState = {};
  for (const f of fields) {
    const t = defaultTerm(f);
    const s = t ? stateOf([f], t) : null;
    if (s?.[f.field]) out[f.field] = s[f.field];
  }
  return out;
}

/** The state with every locked field holding its default: a locked filter cannot be cleared or changed on screen. */
export function withLocked(fields: PanelField[], state: PanelState, start: PanelState): PanelState {
  const out = { ...state };
  for (const f of fields) if (f.locked && start[f.field]) out[f.field] = start[f.field];
  return out;
}

/** `base` (a filter set from outside the panel, which it cannot show) with the locked filters' terms put in, or null
 *  when it holds them already: a locked filter holds also under a saved view the panel cannot show. */
export function withLockedFilter(base: unknown, locked: FilterNode | null): FilterNode | null {
  if (!locked) return null;
  const want: unknown[] = 'and' in (locked as object) ? (locked as { and: unknown[] }).and : [locked];
  const b = base as { and?: unknown } | null;
  const have: unknown[] = b && typeof b === 'object' ? (Array.isArray(b.and) ? b.and : [b]) : [];
  const missing = want.filter((t) => !have.some((h) => JSON.stringify(h) === JSON.stringify(t)));
  if (!missing.length) return null;
  const all = [...have, ...missing];
  return (all.length === 1 ? all[0] : { and: all }) as FilterNode;
}

/** Up to 20 fields: those before `more_after` always show, the rest fold behind "More filters". Indexes into the
 * configured fields; no `more_after` (or one past the end) keeps every field in the main group. */
export function splitMore<T>(fields: T[], moreAfter: unknown): { main: T[]; more: T[] } {
  const n = typeof moreAfter === 'number' && Number.isInteger(moreAfter) && moreAfter >= 1 ? moreAfter : fields.length;
  return { main: fields.slice(0, n), more: fields.slice(n) };
}

/** Presets a field offers: the configured ones (or the defaults) whose span the server serves. */
export function presetsOf(f: PanelField, meta: EntityMeta | null): Preset[] {
  const spans = meta?.list?.spans;
  return (f.presets ?? DEFAULT_PRESETS).filter((p) => !spans || spans.includes(typeof p === 'string' ? p : p.span));
}

const pad = (n: number) => String(n).padStart(2, '0');
const ymd = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const dayOf = (s: string): Date | null => {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  if (!m) return null;
  const d = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return Number.isNaN(d.getTime()) ? null : d;
};
const nextDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1);
const prevDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate() - 1);

/** A bound of a range: dates as `YYYY-MM-DD`, timestamps as the local midnight (RFC 3339). `to` is the day after
 * the last day shown (the API's `to` is exclusive). */
function bound(day: string, type: string, exclusiveEnd: boolean): string | null {
  const d = dayOf(day);
  if (!d) return null;
  const b = exclusiveEnd ? nextDay(d) : d;
  return type === 'timestamp' ? b.toISOString() : ymd(b);
}
/** A wire bound back to the day the input shows. */
function dayOfBound(v: unknown, exclusiveEnd: boolean): string | null {
  if (typeof v !== 'string') return null;
  const d = /^\d{4}-\d{2}-\d{2}$/.test(v) ? dayOf(v) : new Date(v);
  if (!d || Number.isNaN(d.getTime())) return null;
  return ymd(exclusiveEnd ? prevDay(d) : d);
}

/** One widget's value as a wire term, or null while it holds nothing. `type` is the field's shape (`wireType`). */
export function termOf(f: PanelField, v: PanelValue | undefined, type: string): Term | null {
  if (!v || !isKind(f.kind)) return null;
  const conv = (s: string): unknown => (type === 'int' ? Number(s) : s);
  switch (f.kind) {
    case 'chips':
    case 'values':
      return v.values?.length ? { field: f.field, op: f.op === 'not_in' ? 'not_in' : several(type) ? 'contains_any' : 'in', values: v.values.map(conv) } : null;
    case 'ref':
      return v.value ? { field: f.field, op: 'eq', value: conv(v.value) } : null;
    case 'yes_no': {
      const a = v[yesNoKey(type)];
      if (a !== 'true' && a !== 'false') return null;
      if (points(type)) return { field: f.field, op: a === 'true' ? 'is_not_empty' : 'is_empty' };
      return { field: f.field, op: 'eq', value: a === 'true' };
    }
    case 'date_range': {
      const from = v.from ? bound(v.from, type, false) : null;
      const to = v.to ? bound(v.to, type, true) : null;
      if (!from && !to) return null;
      return { field: f.field, op: 'range', ...(from ? { from } : {}), ...(to ? { to } : {}) };
    }
    case 'text': {
      const s = v.value?.trim();
      return s ? { field: f.field, op: textOp(f.op), value: conv(s) } : null;
    }
    case 'ranges': {
      const r = rangeOf(f, v.range);
      if (!r) return null;
      const num = (n: number): unknown => (type === 'decimal' && !Number.isInteger(n) ? String(n) : n);
      return { field: f.field, op: 'range', ...(r.from !== undefined ? { from: num(r.from) } : {}), ...(r.to !== undefined ? { to: num(r.to) } : {}) };
    }
    case 'presets': {
      if (!v.preset) return null;
      const [span, n] = v.preset.split(':');
      return n ? { field: f.field, op: 'relative', span, n: Number(n) } : { field: f.field, op: 'relative', span };
    }
  }
}

/** The named range a widget value points at (its index), if the field lists it. */
export function rangeOf(f: PanelField, key: string | undefined): NumberRange | undefined {
  if (!key || !/^\d+$/.test(key)) return undefined;
  return f.ranges?.[Number(key)];
}

/** The panel's wire filter: an AND of its widgets' terms (null when nothing is set). */
export function filterOf(fields: PanelField[], state: PanelState, typeOf: (field: string) => string): FilterNode | null {
  const terms = fields.map((f) => termOf(f, state[f.field], typeOf(f.field))).filter((t): t is Term => !!t);
  if (!terms.length) return null;
  return terms.length === 1 ? terms[0] : { and: terms };
}

/** Every operator a kind may have written (over any field shape), to read a filter back into the widgets. */
const READS: Record<FilterPanelKind, string[]> = {
  chips: ['in', 'contains_any', 'not_in'],
  date_range: ['range'],
  presets: ['relative'],
  ref: ['eq'],
  yes_no: ['eq', 'is_not_empty', 'is_empty'],
  text: ['contains', 'eq'],
  ranges: ['range'],
  values: ['in', 'contains_any'],
};

/** A wire filter back into the panel's state when every term is one widget's (its field and operator, once each);
 * else null (a filter set elsewhere, e.g. a saved view with OR groups: the panel says so instead of guessing). */
export function stateOf(fields: PanelField[], filter: unknown): PanelState | null {
  if (filter === null || filter === undefined) return {};
  if (typeof filter !== 'object') return null;
  const terms: any[] = Array.isArray((filter as any).and) ? (filter as any).and : [filter];
  const out: PanelState = {};
  const seen = new Set<PanelField>();
  for (const t of terms) {
    const f = t && typeof t === 'object' ? fields.find((x) => x.field === t.field && isKind(x.kind) && READS[x.kind].includes(t.op) && (x.kind !== 'chips' || (t.op === 'not_in') === (x.op === 'not_in')) && (x.kind !== 'text' || t.op === textOp(x.op))) : undefined;
    if (!f || seen.has(f)) return null;
    seen.add(f);
    // a presence answer sits beside the field's other widget (a picker); anything else is the field's one value
    const presence = f.kind === 'yes_no' && (t.op === 'is_not_empty' || t.op === 'is_empty');
    if (!presence && Object.keys(out[f.field] ?? {}).some((k) => k !== 'present')) return null;
    switch (f.kind) {
      case 'chips':
      case 'values':
        if (!Array.isArray(t.values) || !t.values.length) return null;
        out[f.field] = { ...out[f.field], values: t.values.map(String) };
        break;
      case 'ref':
        out[f.field] = { ...out[f.field], value: String(t.value) };
        break;
      case 'text':
        if (t.value === undefined || t.value === null || t.value === '') return null;
        out[f.field] = { ...out[f.field], value: String(t.value) };
        break;
      case 'yes_no':
        if (presence) {
          if ('value' in t) return null;
          out[f.field] = { ...out[f.field], present: String(t.op === 'is_not_empty') };
          break;
        }
        if (typeof t.value !== 'boolean') return null;
        out[f.field] = { value: String(t.value) };
        break;
      case 'date_range': {
        const from = t.from === undefined ? '' : dayOfBound(t.from, false);
        const to = t.to === undefined ? '' : dayOfBound(t.to, true);
        if (from === null || to === null) return null;
        out[f.field] = { ...out[f.field], from, to };
        break;
      }
      case 'ranges': {
        // the named range this term is, bound for bound; any other range was set elsewhere
        const same = (a: unknown, b: number | undefined) => (a === undefined ? b === undefined : b !== undefined && Number(a) === b);
        const i = (f.ranges ?? []).findIndex((r) => same(t.from, r.from) && same(t.to, r.to));
        if (i < 0) return null;
        out[f.field] = { ...out[f.field], range: String(i) };
        break;
      }
      case 'presets': {
        const key = t.n === undefined ? String(t.span) : `${t.span}:${t.n}`;
        if (!(f.presets ?? DEFAULT_PRESETS).some((p) => presetKey(p) === key)) return null;
        out[f.field] = { ...out[f.field], preset: key };
        break;
      }
    }
  }
  return out;
}

/** How many widgets hold a value (shown on a folded panel). */
export const activeCount = (fields: PanelField[], state: PanelState, typeOf: (field: string) => string) =>
  fields.filter((f) => termOf(f, state[f.field], typeOf(f.field))).length;

/** The node id of a target table's query (controls name their tables by node id). */
export function targetQuery(root: unknown, id: string): string | undefined {
  return targetNode(root, id)?.props.query;
}

/** The block node a panel targets (a list reading a query), anywhere in the document. */
export function targetNode(root: unknown, id: string): { id: string; props: Record<string, any> } | undefined {
  let found: any;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object' || found) return;
    if (n.type === 'block' && n.id === id && typeof n.props?.query === 'string') found = n;
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return found;
}

/** review #454: what a served filter says beside its choices: that they could not be read (any filter, review #469),
 *  "…" while a linked one's narrowed choices are read, or that its parent's value leaves none; null when it says
 *  nothing. */
export function noteOf(ctx: { s(key: string, fallback: string): string }, narrowing: boolean, failed: boolean, none: boolean): string | null {
  // review #469, 2: a read that failed is said, a linked filter's or not
  if (failed) return ctx.s('filter.panel.unread', 'The choices could not be read.');
  if (narrowing) return '…';
  return none ? ctx.s('filter.panel.none_left', 'None for this choice.') : null;
}

/** Options of a chips or ref widget: the query's rows when it has one, else the lifecycle states or the field's
 * closed list; a chips field's own `options` keeps only those values, in its order. */
export function optionsOf(f: PanelField, fm: FieldMeta, meta: EntityMeta, rows: Record<string, unknown>[], read?: { value: string; label: string }[] | null, holds: string[] = []): { value: string; label: string }[] {
  if (read) {
    // an option's words are the field's own; a record's are its display, as the server sends it
    const own = new Map((meta.status_field === fm.name ? meta.states : (fm.options ?? [])).map((o) => [o.value, o.label]));
    const got = read.map((o) => ({ value: o.value, label: own.get(o.value) ?? o.label }));
    const out = f.options ? f.options.flatMap((v) => got.filter((o) => o.value === v)) : got;
    // a value the widget holds (a default) that no row holds is still drawn, so the person sees what filters the list
    const gone = holds.filter((v) => !out.some((o) => o.value === v)).map((v) => ({ value: v, label: own.get(v) ?? v }));
    return [...out, ...gone];
  }
  // a picked set of a field with no list of its own that the values route does not read: the agency's own words
  if (f.served && f.options?.length && !(meta.status_field === fm.name ? meta.states : fm.options)?.length && !valuesServed(f.field, meta)) return f.options.map((v) => ({ value: v, label: v }));
  if (f.query) return rows.filter((r) => r[f.value ?? 'id'] !== undefined && r[f.value ?? 'id'] !== null).map((r) => ({ value: String(r[f.value ?? 'id']), label: String(r[f.option_label ?? 'name'] ?? r[f.value ?? 'id']) }));
  const all = meta.status_field === fm.name ? meta.states : (fm.options ?? []);
  if (!f.options) return all;
  return f.options.flatMap((v) => all.filter((o) => o.value === v));
}

/** One choice of a `values` widget: its words, and how many rows of the list hold it (null when not read). */
export type ValueChoice = { value: string; label: string; count: number | null };

/** What a `values` widget lists: first the chosen values the read did not answer (a search left them out, a filter
 * beside this one hides them), so each can be taken off, then the values read. A closed list's words come from the
 * metadata, a reference's from the server; `known` holds the names seen before. A chosen record whose name was never
 * read (a saved view just opened) shows `unnamed`, one the server names for nobody or not for this reader `nameless`:
 * never its id. */
export function valueChoices(fm: FieldMeta, meta: EntityMeta, read: ValueInUse[], chosen: string[], known: Record<string, string>, unnamed: string, nameless: string): ValueChoice[] {
  const words = meta.status_field === fm.name ? meta.states : (fm.options ?? []);
  const label = (value: string, own: string | null, none: string) => own ?? words.find((o) => o.value === value)?.label ?? known[value] ?? (fm.ref ? none : value);
  const missing = chosen.filter((v) => !read.some((r) => r.value === v));
  return [...missing.map((value) => ({ value, label: label(value, null, unnamed), count: null })), ...read.map((r) => ({ value: r.value, label: label(r.value, r.label, nameless), count: r.count }))];
}

/** Whether a `values` widget has a search box: the server searches what it words itself (a text, a record's name),
 * never a closed list. */
export const findable = (fm: FieldMeta, meta: EntityMeta): boolean => meta.status_field !== fm.name && !(fm.options ?? []).length;

/** The panel's filter without one field: what narrows that field's own choices (its chosen values must not, or only
 * they would come back). */
export const besides = (fields: PanelField[], state: PanelState, field: string, typeOf: (field: string) => string): string => {
  const f = filterOf(
    fields.filter((x) => x.field !== field),
    state,
    typeOf,
  );
  return f ? JSON.stringify(f) : '';
};
