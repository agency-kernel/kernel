// The records API's filter vocabulary on the client side (docs/filters.md): the wire form of a filter, and the bar's editable state (AND of groups, OR inside a group). Entity-agnostic: field
// kinds come from the blueprint (compile time) or the entity meta (run time); the server checks everything again.
import { FILTER_OPS, FILTER_SPANS, type FilterOp } from '@s4/schema';

export type Term = { field: string; op: FilterOp; value?: unknown; values?: unknown[]; from?: unknown; to?: unknown; span?: string; n?: number };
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
      return d.value === '' ? null : { field: d.field, op: d.op, value: conv(d.value) };
    case 'in':
    case 'not_in':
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
export const stateKey = { filter: (t: string) => `filter:${t}`, columns: (t: string) => `columns:${t}`, sort: (t: string) => `sort:${t}` };
