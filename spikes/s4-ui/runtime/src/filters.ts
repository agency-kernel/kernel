// The records API's filter vocabulary on the client side (docs/filters.md): the wire form of a filter, and the bar's editable state (AND of groups, OR inside a group). Entity-agnostic: field
// kinds come from the blueprint (compile time) or the entity meta (run time); the server checks everything again.
import { FILTER_OPS, FILTER_SPANS, TIMEFRAME_CALENDAR_SPANS, type FilterOp } from '@s4/schema';
import { getPath } from './core.ts';

export type Term = { field: string; op: FilterOp; value?: unknown; values?: unknown[]; from?: unknown; to?: unknown; span?: string; n?: number; back?: number };
export type FilterNode = Term | { and: FilterNode[] } | { or: FilterNode[] };
export const SPANS_WITH_N = new Set(['last_days', 'next_days']);
export const DEFAULT_SPANS: readonly string[] = FILTER_SPANS;

/** One editable term of the bar (strings, as the inputs hold them). */
export type DraftTerm = { field: string; op: FilterOp | ''; value: string; values: string[]; from: string; to: string; span: string; n: string };
/** AND over groups, OR inside a group. */
export type Draft = DraftTerm[][];

export const emptyTerm = (field: string): DraftTerm => ({ field, op: '', value: '', values: [], from: '', to: '', span: '', n: '' });

/** A draft term as a wire term, or null while incomplete. `type` converts values (int, bool, timestamps). */
export function termOf(d: DraftTerm, type: string): Term | null {
  const conv = (v: string): unknown => (type === 'int' ? Number(v) : type === 'bool' ? v === 'true' : v);
  const bound = (v: string): unknown => (type === 'timestamp' ? new Date(v).toISOString() : type === 'int' ? Number(v) : v);
  switch (d.op) {
    case '':
      return null;
    case 'eq':
    case 'contains':
    case 'starts_with':
      return d.value === '' ? null : { field: d.field, op: d.op, value: conv(d.value) };
    case 'in':
    case 'not_in':
    case 'contains_any':
      return d.values.length ? { field: d.field, op: d.op, values: d.values.map(conv) } : null;
    case 'range':
      if (!d.from && !d.to) return null;
      return { field: d.field, op: 'range', ...(d.from ? { from: bound(d.from) } : {}), ...(d.to ? { to: bound(d.to) } : {}) };
    case 'relative':
      if (!d.span) return null;
      if (SPANS_WITH_N.has(d.span)) {
        const n = Number(d.n);
        return Number.isInteger(n) && n >= 1 ? { field: d.field, op: 'relative', span: d.span, n } : null;
      }
      return { field: d.field, op: 'relative', span: d.span };
    case 'is_empty':
    case 'is_not_empty':
      return { field: d.field, op: d.op };
  }
}

/** The wire filter of a draft (null when nothing is set). */
export function filterOf(draft: Draft, typeOf: (field: string) => string): FilterNode | null {
  const groups = draft
    .map((g) => g.map((t) => termOf(t, typeOf(t.field))).filter((t): t is Term => !!t))
    .filter((g) => g.length)
    .map((g): FilterNode => (g.length === 1 ? g[0] : { or: g }));
  if (!groups.length) return null;
  return groups.length === 1 ? groups[0] : { and: groups };
}

/** A wire filter back into a draft, when the bar can show it (AND of terms or OR groups of terms); else null. */
export function draftOf(f: FilterNode | null | undefined): Draft | null {
  if (!f) return [];
  const toDraft = (t: any): DraftTerm | null => {
    if (!t || typeof t !== 'object' || typeof t.field !== 'string' || !(FILTER_OPS as readonly string[]).includes(t.op)) return null;
    const s = (v: unknown) => (v === undefined || v === null ? '' : String(v));
    return { field: t.field, op: t.op, value: s(t.value), values: (t.values ?? []).map(s), from: s(t.from), to: s(t.to), span: s(t.span), n: s(t.n) };
  };
  const group = (n: any): DraftTerm[] | null => {
    if (n && Array.isArray(n.or)) {
      const ts = n.or.map(toDraft);
      return ts.every(Boolean) ? (ts as DraftTerm[]) : null;
    }
    const t = toDraft(n);
    return t ? [t] : null;
  };
  const top = (f as any).and ? (f as any).and : [f];
  if (!Array.isArray(top)) return null;
  const gs = top.map(group);
  return gs.every(Boolean) ? (gs as Draft) : null;
}

/** Sort as stored in a view (`{ field, dir }`) ↔ the list's `sort` argument (`field` or `-field`). */
export type ViewSort = { field: string; dir: 'asc' | 'desc' };
export function sortParam(s: ViewSort | string | null | undefined): string {
  if (!s) return '';
  if (typeof s === 'string') return s;
  return s.dir === 'desc' ? `-${s.field}` : s.field;
}
export function viewSort(param: string): ViewSort | null {
  if (!param) return null;
  return param.startsWith('-') ? { field: param.slice(1), dir: 'desc' } : { field: param, dir: 'asc' };
}

/** Page state keys a control block shares with its target table. */
export const stateKey = { filter: (t: string) => `filter:${t}`, columns: (t: string) => `columns:${t}`, sort: (t: string) => `sort:${t}`, preset: (t: string) => `preset:${t}`, tab: (t: string) => `tab:${t}`, timeframe: (t: string) => `timeframe:${t}` };

/**
 * A wire filter with each term's `field` renamed by `fields` (G-PCL-33: a chart series of another entity than its
 * control's receives the control's filter under its own field names). Every term at any depth is renamed, values
 * never; a field the map does not name, a filter that is not JSON and an empty one are kept as they are. A field
 * mapped to null is left out (G-PCL-34: the series is not narrowed by it): its terms are dropped, an `and` keeps the
 * others (one left: that one), and an `or` holding one is dropped whole, as it no longer narrows; so is a `not` holding
 * one at any depth, as the rest of it would leave out more than the control asked; nothing left: no filter (''). An `exists`' `where` names another entity's fields and is kept as it is.
 */
export function renameFilterFields(filter: string, fields: Record<string, string | null> | undefined): string {
  if (!filter || !fields || !Object.keys(fields).length) return filter;
  let f: unknown;
  try {
    f = JSON.parse(filter);
  } catch {
    return filter;
  }
  const OUT = Symbol('left out');
  const leaves = (n: unknown): boolean => {
    if (!n || typeof n !== 'object') return false;
    if (walk(n) === OUT) return true;
    return Object.entries(n).some(([k, v]) => k !== 'where' && leaves(v));
  };
  const walk = (n: unknown): unknown => {
    if (Array.isArray(n)) return n.map(walk);
    if (!n || typeof n !== 'object') return n;
    const o = n as Record<string, unknown>;
    if (typeof o.field === 'string' && Object.hasOwn(fields, o.field) && fields[o.field] === null) return OUT;
    if (Array.isArray(o.and)) {
      const kept = o.and.map(walk).filter((x) => x !== OUT);
      return kept.length === 0 ? OUT : kept.length === 1 ? kept[0] : { ...o, and: kept };
    }
    if (Array.isArray(o.or)) {
      const each = o.or.map(walk);
      return each.includes(OUT) ? OUT : { ...o, or: each };
    }
    if (o.not !== undefined) {
      return leaves(o.not) ? OUT : { ...o, not: walk(o.not) };
    }
    // an `exists`' `where` names the related entity's fields, not the chart's: kept as it is
    return Object.fromEntries(Object.entries(o).map(([k, v]) => [k, k === 'field' && typeof v === 'string' && Object.hasOwn(fields, v) ? fields[v] : k === 'field' || k === 'where' ? v : walk(v)]));
  };
  const out = walk(f);
  return out === OUT ? '' : JSON.stringify(out);
}

/** Two wire filters (JSON text) that must both hold: a block's fixed `filter` arg and the one its controls add (filter
 * bar, saved view, calendar window). Neither replaces the other: `{"and":[fixed, added]}`, top-level ANDs flattened.
 * One empty: the other unchanged. Text that is not JSON is wrapped as is, so the server refuses it rather than the
 * page silently widening to the added filter alone. */
export function andFilters(fixed: string | undefined, added: string | undefined): string {
  if (!fixed) return added ?? '';
  if (!added) return fixed;
  let a: unknown, b: unknown;
  try {
    a = JSON.parse(fixed);
    b = JSON.parse(added);
  } catch {
    return `{"and":[${fixed},${added}]}`;
  }
  const parts = (n: unknown): unknown[] => (n && typeof n === 'object' && !Array.isArray(n) && Object.keys(n).length === 1 && Array.isArray((n as any).and) ? (n as any).and : [n]);
  return JSON.stringify({ and: [...parts(a), ...parts(b)] });
}

/**
 * A list narrowed to the page's record (`filter_from`, G81): the equality filters (`f.<field>`) its bindings give, read
 * from the page scope (`<data>.<field>` the page's record, `params.<name>` the route) or quoted literals. `null` when a
 * value is missing or empty (the record not read yet, or without that field): the block then asks nothing, since an
 * empty filter is dropped from the request and the list would come back unfiltered. Only a string or a number narrows.
 */
export function narrowArgs(filterFrom: Record<string, string> | undefined, scope: Record<string, unknown>): Record<string, string> | null {
  const out: Record<string, string> = {};
  for (const [field, b] of Object.entries(filterFrom ?? {})) {
    const v: unknown = /^"[^"]*"$|^'[^']*'$/.test(b) ? b.slice(1, -1) : getPath(scope, b);
    if ((typeof v !== 'string' && typeof v !== 'number') || String(v) === '') return null;
    out[`f.${field}`] = String(v);
  }
  return out;
}

/** A block's query args: its fixed args, then its own list controls (`extra`: search, sort, page, filters). A control's
 * `filter` is ANDed with a fixed one (G104), never put in its place; every other control key wins as before. */
export function withControls(fixed: Record<string, string>, extra: Record<string, string> = {}): Record<string, string> {
  const out = { ...fixed, ...extra };
  const f = andFilters(fixed.filter, extra.filter);
  if (f) out.filter = f;
  return out;
}

/** Tabs as filter presets over one table (G64). */
export type TabPresets = { target: string; items: { id: string; label: string; where?: unknown }[] };

/** The active preset: the one the address names under the tabs node's id, else the first. */
export function activePreset(presets: TabPresets, nodeId: string, params: Record<string, unknown> | undefined): TabPresets['items'][number] {
  const asked = params?.[nodeId];
  return presets.items.find((p) => p.id === asked) ?? presets.items[0];
}

/** The page state under the tabs: the active preset's `where` under the table's own key (`preset:<table>`), which no
 * control writes. The filter its controls set (a filter bar, a saved view) stays as they wrote it, so a bar inside
 * the tab never reads the preset back as its own. The tab's name goes with it (`tab:<table>`), for the file the table
 * exports. */
export function presetState(presets: TabPresets, active: TabPresets['items'][number], state: Record<string, string>): Record<string, string> {
  const out = { ...state };
  delete out[stateKey.preset(presets.target)];
  out[stateKey.tab(presets.target)] = active.label;
  if (active.where) out[stateKey.preset(presets.target)] = JSON.stringify(active.where);
  return out;
}

/** The state `table` reads its rows under, for a block anywhere on the page: a strip hands its tab's preset only to what
 * is inside it (`presetState`), so a block above the strip finds it here, from the page and its address. */
export function stateOfTable(root: unknown, table: string, state: Record<string, string> | undefined, params: Record<string, unknown> | undefined): Record<string, string> {
  let out = { ...state };
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (n.type === 'tabs' && n.presets?.target === table) out = presetState(n.presets, activePreset(n.presets, n.id, params), out);
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return out;
}

/** The filter a table sends from page state: its preset's ANDed with its controls', never one in place of the other,
 * and then with its timeframe's (`timeframe@1`, f-stats-period). */
export function tableFilter(state: Record<string, string> | undefined, table: string): string {
  return andFilters(controlsFilter(state, table), state?.[stateKey.timeframe(table)]);
}
function controlsFilter(state: Record<string, string> | undefined, table: string): string {
  return andFilters(state?.[stateKey.preset(table)], state?.[stateKey.filter(table)]);
}

/** What a table's own filter (`filters`, sent as `f.<field>=value`) draws for its field (G-PCW-24): its choices (a
 *  query's rows, the list's states, the field's options), yes/no for a field filtered by `eq` alone (a yes/no
 *  field), a text box for a text filtered by `in`, or nothing (null): a number or a date filters by a range, which a
 *  filter bar draws, and a reference without a query has no choices to offer. The compiler refuses a null. */
export type TableFilterControl = 'choice' | 'yesno' | 'text' | null;
export function tableFilterControl(f: { query?: unknown }, choices: number, ref: boolean, ops: readonly string[]): TableFilterControl {
  if (f.query || choices > 0) return 'choice';
  if (ref) return null;
  if (ops.includes('in')) return 'text';
  if (ops.includes('eq') && !ops.includes('range')) return 'yesno';
  return null;
}

// ---- f-stats-period: one period for a dashboard (`timeframe@1`) and a tile's comparison with the period before.

/** Most periods back the kernel takes by default (`records.filter_max_back`). */
export const TIMEFRAME_MAX_BACK = 12;
export type TimeframeChoice = string | { span: string; n: number };
/** A choice as the address and the buttons key it: `this_month`, `last_days:30`, `all`. */
export const timeframeKey = (c: TimeframeChoice): string => (typeof c === 'string' ? c : `${c.span}:${c.n}`);
/** The term a choice sends on a target's date field; null for all time. */
export function timeframeTerm(field: string, c: TimeframeChoice): Term | null {
  if (c === 'all') return null;
  return typeof c === 'string' ? { field, op: 'relative', span: c } : { field, op: 'relative', span: c.span, n: c.n };
}
/** The same calendar span one period earlier; null for a counted span (it has no calendar edges) or past the limit. */
export function previousTerm(t: Term | null | undefined): Term | null {
  if (!t || t.op !== 'relative' || !(TIMEFRAME_CALENDAR_SPANS as readonly string[]).includes(t.span ?? '')) return null;
  const back = (t.back ?? 0) + 1;
  return back > TIMEFRAME_MAX_BACK ? null : { ...t, back };
}
/** The default choices of a `timeframe@1`. */
export const DEFAULT_TIMEFRAMES: TimeframeChoice[] = ['this_month', 'last_3_months', 'this_year', 'all'];
/** A `timeframe@1`'s current choice: the one the address names under the node's id, else its first. */
export function timeframeChoice(props: { spans?: TimeframeChoice[]; [k: string]: unknown }, nodeId: string, params: Record<string, unknown> | undefined): TimeframeChoice {
  const cs = props.spans ?? DEFAULT_TIMEFRAMES;
  return cs.find((c) => timeframeKey(c) === params?.[nodeId]) ?? cs[0];
}
/** The page state every `timeframe@1` of a page gives its targets (`timeframe:<target>`, a term on the target's date
 * field), read from the address: it is in place on the first render, so no target reads once without it. */
export function timeframeState(root: unknown, params: Record<string, unknown> | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (n.type === 'block' && n.block === 'timeframe@1' && n.props) {
      const p = n.props;
      const c = timeframeChoice(p, n.id, params);
      for (const t of p.targets ?? []) {
        const term = timeframeTerm(p.fields?.[t] ?? p.field, c);
        if (term) out[stateKey.timeframe(t)] = JSON.stringify(term);
      }
    }
    for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
  };
  visit(root);
  return out;
}
/** The args a page data entry is read with: its own, narrowed by the period that targets it. */
export function entryArgs(args: Record<string, string>, periods: Record<string, string>, name: string): Record<string, string> {
  const filter = periods[stateKey.timeframe(name)];
  return filter ? withControls(args, { filter }) : args;
}
/** A compared tile's filter one period back: its preset and controls as they are, its period moved back; null
 * without a calendar period. */
export function previousFilter(state: Record<string, string> | undefined, tile: string): string | null {
  let t: Term | null = null;
  try {
    t = JSON.parse(state?.[stateKey.timeframe(tile)] ?? 'null');
  } catch {
    return null;
  }
  const prev = previousTerm(t);
  return prev ? andFilters(controlsFilter(state, tile), JSON.stringify(prev)) : null;
}
/** The change from the period before: none when it counted nothing (RULE-DSH-005) or a count is not a number. */
export function trend(now: unknown, before: unknown): { dir: 'up' | 'down' | 'flat'; pct: number } | null {
  if (typeof now !== 'number' || typeof before !== 'number' || !Number.isFinite(now) || !Number.isFinite(before) || before === 0) return null;
  const pct = Math.round(((now - before) / Math.abs(before)) * 100);
  return { dir: pct > 0 ? 'up' : pct < 0 ? 'down' : 'flat', pct };
}
