// `filter-panel@1` logic shared by the web and native renderers: a field's widget value ↔ one term of the records
// API's filter (docs/filters.md), the whole panel ↔ an AND of terms, and which widgets a field may show (the operator
// its kind emits must be one the server serves for the field; anything else renders nothing).
import { FILTER_PANEL_KINDS, FILTER_PANEL_OP, type FilterPanelKind } from '@s4/schema';
import type { EntityMeta, FieldMeta, FilterNode, Term } from '@s4/runtime';

export type Preset = string | { span: string; n: number };
export type PanelField = { field: string; kind: string; label?: string; query?: string; value?: string; option_label?: string; presets?: Preset[] };
/** What a widget holds, as its inputs hold it (strings): chip values, a date range (inclusive days), a preset key, a value. */
export type PanelValue = { values?: string[]; from?: string; to?: string; preset?: string; value?: string };
export type PanelState = Record<string, PanelValue>;

export const DEFAULT_PRESETS: Preset[] = ['today', 'this_week', 'this_month'];
export const presetKey = (p: Preset): string => (typeof p === 'string' ? p : `${p.span}:${p.n}`);
const isKind = (k: string): k is FilterPanelKind => (FILTER_PANEL_KINDS as readonly string[]).includes(k);

/** The field types each kind fits (a kind on another type renders nothing). */
const FITS: Record<FilterPanelKind, (type: string) => boolean> = {
  chips: (t) => t !== 'bool' && t !== 'date' && t !== 'timestamp',
  date_range: (t) => t === 'date' || t === 'timestamp',
  presets: (t) => t === 'date' || t === 'timestamp',
  ref: (t) => t !== 'bool' && t !== 'date' && t !== 'timestamp',
  yes_no: (t) => t === 'bool',
};

/** Whether a field's widget is shown: a known kind, a field the entity serves, its operator served for the field. */
export function shown(f: PanelField, meta: EntityMeta | null): FieldMeta | null {
  if (!meta || !isKind(f.kind)) return null;
  const fm = meta.fields.find((x) => x.name === f.field);
  if (!fm || !FITS[f.kind](fm.type)) return null;
  const ops = meta.list?.operators?.[f.field];
  return ops && ops.includes(FILTER_PANEL_OP[f.kind]) ? fm : null;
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

/** One widget's value as a wire term, or null while it holds nothing. `type` is the field's type. */
export function termOf(f: PanelField, v: PanelValue | undefined, type: string): Term | null {
  if (!v || !isKind(f.kind)) return null;
  const conv = (s: string): unknown => (type === 'int' ? Number(s) : s);
  switch (f.kind) {
    case 'chips':
      return v.values?.length ? { field: f.field, op: 'in', values: v.values.map(conv) } : null;
    case 'ref':
      return v.value ? { field: f.field, op: 'eq', value: conv(v.value) } : null;
    case 'yes_no':
      return v.value === 'true' || v.value === 'false' ? { field: f.field, op: 'eq', value: v.value === 'true' } : null;
    case 'date_range': {
      const from = v.from ? bound(v.from, type, false) : null;
      const to = v.to ? bound(v.to, type, true) : null;
      if (!from && !to) return null;
      return { field: f.field, op: 'range', ...(from ? { from } : {}), ...(to ? { to } : {}) };
    }
    case 'presets': {
      if (!v.preset) return null;
      const [span, n] = v.preset.split(':');
      return n ? { field: f.field, op: 'relative', span, n: Number(n) } : { field: f.field, op: 'relative', span };
    }
  }
}

/** The panel's wire filter: an AND of its widgets' terms (null when nothing is set). */
export function filterOf(fields: PanelField[], state: PanelState, typeOf: (field: string) => string): FilterNode | null {
  const terms = fields.map((f) => termOf(f, state[f.field], typeOf(f.field))).filter((t): t is Term => !!t);
  if (!terms.length) return null;
  return terms.length === 1 ? terms[0] : { and: terms };
}

/** A wire filter back into the panel's state when every term is one widget's (its field and operator, once each);
 * else null (a filter set elsewhere, e.g. a saved view with OR groups: the panel says so instead of guessing). */
export function stateOf(fields: PanelField[], filter: unknown): PanelState | null {
  if (filter === null || filter === undefined) return {};
  if (typeof filter !== 'object') return null;
  const terms: any[] = Array.isArray((filter as any).and) ? (filter as any).and : [filter];
  const out: PanelState = {};
  for (const t of terms) {
    const f = t && typeof t === 'object' ? fields.find((x) => x.field === t.field && isKind(x.kind) && FILTER_PANEL_OP[x.kind] === t.op) : undefined;
    if (!f || out[f.field]) return null;
    switch (f.kind) {
      case 'chips':
        if (!Array.isArray(t.values)) return null;
        out[f.field] = { values: t.values.map(String) };
        break;
      case 'ref':
        out[f.field] = { value: String(t.value) };
        break;
      case 'yes_no':
        if (typeof t.value !== 'boolean') return null;
        out[f.field] = { value: String(t.value) };
        break;
      case 'date_range': {
        const from = t.from === undefined ? '' : dayOfBound(t.from, false);
        const to = t.to === undefined ? '' : dayOfBound(t.to, true);
        if (from === null || to === null) return null;
        out[f.field] = { from, to };
        break;
      }
      case 'presets': {
        const key = t.n === undefined ? String(t.span) : `${t.span}:${t.n}`;
        if (!(f.presets ?? DEFAULT_PRESETS).some((p) => presetKey(p) === key)) return null;
        out[f.field] = { preset: key };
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
  let q: string | undefined;
  const visit = (n: any) => {
    if (!n || typeof n !== 'object' || q) return;
    if (n.type === 'block' && n.id === id && typeof n.props?.query === 'string') q = n.props.query;
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return q;
}

/** Options of a chips or ref widget: the query's rows when it has one, else the lifecycle states or the field's
 * closed list. */
export function optionsOf(f: PanelField, fm: FieldMeta, meta: EntityMeta, rows: Record<string, unknown>[]): { value: string; label: string }[] {
  if (f.query) return rows.filter((r) => r[f.value ?? 'id'] !== undefined && r[f.value ?? 'id'] !== null).map((r) => ({ value: String(r[f.value ?? 'id']), label: String(r[f.option_label ?? 'name'] ?? r[f.value ?? 'id']) }));
  if (meta.status_field === fm.name) return meta.states;
  return fm.options ?? [];
}
