// The picker of a field with a declared source (ADR 035), shared by the web and native renderers: which records it asks
// the target's list for, whether it is open for a choice yet, and what a changed parent clears. The server checks every
// write again, so this decides only what is offered. Generic: no entity, field or value is named here.
import { displayOf, type EntityMeta, type FilterNode, type Suggestion } from '@s4/runtime';

/** `source` of a field, as `/v1/meta` serves it. A dependency without `on` comes from the caller's roles, resolved. */
export type Depends = { on?: string; match: string; map?: Record<string, string[]>; values?: string[]; or_empty?: boolean; when_empty?: 'none' | 'any' };
/** What a choice writes in other fields: the server's closed operations (`sources_fill.rs`), no expression. */
export type Fill =
  | { pick: string; map?: Record<string, string>; else?: string; to: string }
  | { join: string[]; with: string; to: string }
  | { split: string; on: string; to: string[] };
export type Source = {
  /** Suggestions of an outside lookup for this text field: the value is the text, never checked against them. */
  connector?: string;
  where: Record<string, string>;
  live: string[];
  depends: Depends[];
  code?: string | null;
  search?: { fields?: string[]; min_length?: number; page_size?: number | null; sort?: string | null; label?: string | null; labels?: string | null } | null;
  auto_select?: boolean;
  /** The text field for a choice outside the list. */
  other?: string | null;
  fill?: Fill[];
  /** The fields `fill` writes that no form does: the server's copy. */
  locked?: string[];
};
type Values = Record<string, unknown>;

export const sourceOf = (m: unknown): Source | undefined => (m as { source?: Source | null } | undefined)?.source ?? undefined;
/** The text field for a choice of `m` outside its list. */
export const otherOf = (m: unknown): string | undefined => sourceOf(m)?.other ?? undefined;
const empty = (v: unknown) => v === undefined || v === null || v === '' || (Array.isArray(v) && !v.length);

/** Whether a single picker shows its clear button: an optional field that holds a choice, or "Other" (no id, the
 *  picker showing its label, the words in their own field). A required field has none. */
export const clearable = (m: { required?: boolean } | null | undefined, value: unknown, shown: string | undefined): boolean =>
  !m?.required && (!empty(value) || (!!otherOf(m) && !!shown));

/** What an option shows: its label in the reader's language (`search.labels`: the exact tag, then the language alone),
 *  else the source's label template, else the target's display. */
export function optionText(s: Source | undefined, target: EntityMeta | null | undefined, row: Values, locale: string): string {
  const by = s?.search?.labels ? row[s.search.labels] : undefined;
  const own = by && typeof by === 'object' ? ((by as Values)[locale] ?? (by as Values)[locale.split('-')[0]]) : undefined;
  return typeof own === 'string' && own ? own : displayOf(s?.search?.label ?? target?.display, row);
}

/** The parents still to be set before anything may be chosen, in declared order. */
export const waitingFor = (s: Source | undefined, values: Values): string[] =>
  (s?.depends ?? []).filter((d) => d.on !== undefined && d.when_empty !== 'any' && empty(values[d.on])).map((d) => d.on!);

const all = (terms: FilterNode[]): FilterNode | undefined => (terms.length > 1 ? { and: terms } : terms[0]);

/** What the source asks of the target, as a records filter. `target` is the target's metadata: a multiple field takes
 *  "contains any of", another one "is one of". `kept` leaves out what only a new choice must fit (live, roles). Null: no
 *  record can fit. */
export function sourceFilter(s: Source, values: Values, target: EntityMeta | null, kept = false): FilterNode | undefined | null {
  const terms: FilterNode[] = Object.entries(s.where).map(([field, value]) => ({ field, op: 'eq', value }) as FilterNode);
  if (s.live.length && !kept && target?.status_field) terms.push({ field: target.status_field, op: 'in', values: s.live } as FilterNode);
  for (const d of s.depends) {
    if (d.on === undefined && kept) continue;
    const v = d.on === undefined ? undefined : values[d.on];
    if (d.on !== undefined && empty(v)) {
      if (d.when_empty === 'any') continue;
      return null;
    }
    // A list asks for a target that fits one of its values.
    const held = (Array.isArray(v) ? v : [v]).map(String);
    const wanted = d.on === undefined ? (d.values ?? []) : d.map ? [...new Set(held.flatMap((x) => d.map![x] ?? []))] : held;
    if (!wanted.length) return null;
    const op = target?.list?.operators?.[d.match]?.includes('contains_any') ? 'contains_any' : 'in';
    const term = { field: d.match, op, values: wanted } as FilterNode;
    terms.push(d.or_empty ? ({ or: [term, { field: d.match, op: 'is_empty' }] } as FilterNode) : term);
  }
  return all(terms);
}

/** The terms of a filter that are all asked (its `and`, else itself). */
const termsOf = (f: FilterNode | undefined): FilterNode[] => (!f ? [] : 'and' in (f as object) ? (f as { and: FilterNode[] }).and : [f]);

/** What fits every one of `rows` (G-PCW-57: a bulk action's picked rows, each under `values`, which win): the terms of
 *  the source's filter for each row, each term once, in one `and` (the kernel bounds a filter's terms and depth). Null
 *  when one row can fit nothing, or there is no row: a list by row is never offered unread. */
export function everyFilter(s: Source, values: Values, rows: readonly Values[], target: EntityMeta | null): FilterNode | undefined | null {
  if (!rows.length) return null;
  const each = new Map<string, FilterNode>();
  for (const r of rows) {
    const f = sourceFilter(s, { ...r, ...values }, target);
    if (f === null) return null;
    for (const t of termsOf(f)) each.set(JSON.stringify(t), t);
  }
  return all([...each.values()]);
}

/** The parents some of `rows` lack (each under `values`), in declared order: no choice fits those rows. */
export const lackedBy = (s: Source | undefined, values: Values, rows: readonly Values[]): string[] =>
  [...new Set(rows.flatMap((r) => waitingFor(s, { ...r, ...values })))];

/** The list controls of the picker's read, or null while it must not read: a parent is empty, the text is too short, or
 *  nothing can fit. With `every` (a bulk action's picked rows), what fits each of them. */
export function pickerArgs(s: Source | undefined, values: Values, target: EntityMeta | null, q: string, every?: readonly Values[]): Record<string, string> | null {
  if (!s) return q ? { q } : {};
  if (!target || tooShort(s, q)) return null;
  const base = every ? everyFilter(s, values, every, target) : sourceFilter(s, values, target);
  if (base === null) return null;
  const ask = (field: string): FilterNode => ({ field, op: 'contains', value: q }) as FilterNode;
  const by = q ? (s.search?.fields ?? []) : [];
  const words = by.length > 1 ? ({ or: by.map(ask) } as FilterNode) : by.length ? ask(by[0]) : undefined;
  // a list by row stays one flat `and` (G-PCW-57)
  const filter = all(every ? [...termsOf(base), ...(words ? [words] : [])] : [base, words].filter((x): x is FilterNode => !!x));
  return {
    ...(q && !words ? { q } : {}),
    ...(filter ? { filter: JSON.stringify(filter) } : {}),
    ...(s.search?.sort ? { sort: s.search.sort } : {}),
    ...(s.search?.page_size ? { limit: String(s.search.page_size) } : {}),
  };
}

const plain = (x: string) => x.trim().replace(/\s+/g, ' ').toLocaleLowerCase();
/** Are two texts one entry to a reader: the same words, whatever their case and spacing? */
export const sameText = (a: string, b: string): boolean => plain(a) === plain(b);

/** The record that adds `text` to the list this source offers: its fixed fields and its parents, so that it fits. Null
 *  when a parent is a mapped value or a list: nothing tells which one it would be. */
export function addedRecord(s: Source | undefined, values: Values, field: string, text: string): Values | null {
  const out: Values = { ...(s?.where ?? {}) };
  for (const d of s?.depends ?? []) {
    const v = d.on === undefined ? undefined : values[d.on];
    if (d.map || typeof v !== 'string' || v === '') return null;
    out[d.match] = v;
  }
  return { ...out, [field]: text.trim().replace(/\s+/g, ' ') };
}

/** The controls of the read that looks for an entry like `text`, archived ones included; the server gives fewer a page
 *  where it is told to. */
export function likeArgs(s: Source | undefined, values: Values, target: EntityMeta | null, text: string): Record<string, string> {
  const base = s && sourceFilter(s, values, target, true);
  return { q: text.trim(), limit: '200', ...(base ? { filter: JSON.stringify(base) } : {}) };
}

/** Letters still missing before the picker searches (0: it may). */
export const tooShort = (s: Source | undefined, q: string): number => Math.max(0, (s?.search?.min_length ?? 0) - q.trim().length);

/** The controls of the read that keeps, of a list chosen under another parent, the ids that still fit; null: none can. */
export function keptArgs(s: Source, values: Values, target: EntityMeta | null, ids: string[]): Record<string, string> | null {
  const base = sourceFilter(s, values, target, true);
  if (base === null) return null;
  return { filter: JSON.stringify(all([...(base ? [base] : []), { field: 'id', op: 'in', values: ids } as FilterNode])), limit: String(ids.length) };
}

/** The single choices to clear when `changed` changes, each once: those that depend on it, and on what that clears. A
 *  list is pruned by its own picker instead. */
export function clearedBy(meta: EntityMeta | null, changed: string, shown: string[]): string[] {
  const out: string[] = [];
  const todo = [changed];
  for (let n = todo.pop(); n !== undefined; n = todo.pop())
    for (const f of meta?.fields ?? []) {
      if (f.name === changed || out.includes(f.name) || !shown.includes(f.name) || f.rules?.multiple) continue;
      if (sourceOf(f)?.depends.some((d) => d.on === n)) (out.push(f.name), todo.push(f.name));
    }
  return out;
}

/** The fields a chosen `row` fills in the form, as the server would: the person may then change them. A field the row
 *  does not carry is left alone. */
export function filledBy(s: Source | undefined, target: EntityMeta | null, row: Values): Values {
  // Choosing from the list takes back an answer outside it.
  const out: Values = s?.other ? { [s.other]: null } : {};
  const put = (to: string, v: unknown) => !s?.locked?.includes(to) && (out[to] = empty(v) ? null : v);
  const read = (f: string) => (f === '$label' ? displayOf(target?.display, row) : row[f]);
  for (const d of s?.fill ?? []) {
    const vs = ('pick' in d ? [d.pick] : 'join' in d ? d.join : [d.split]).map(read);
    if (vs.some((v) => v === undefined)) continue;
    const texts = vs.filter((v) => !empty(v)).map(String);
    if ('join' in d) put(d.to, texts.join(d.with));
    else if ('split' in d) {
      const parts = (texts[0] ?? '').split(d.on);
      const last = d.to.length - 1;
      d.to.forEach((to, i) => put(to, (i === last ? parts.slice(i).join(d.on) : (parts[i] ?? '')).trim()));
    } else put(d.to, !d.map ? vs[0] : texts.length ? (d.map[texts[0]] ?? d.else) : null);
  }
  return out;
}

/** What a chosen suggestion puts in a connector's field `n` (its label, or the part `fill` gives it) and in others. */
export function suggested(s: Source, n: string, item: Suggestion): { text: string; rest: Values } {
  const rest = filledBy(s, { display: '{label}' } as EntityMeta, item as Values);
  return { text: typeof rest[n] === 'string' ? (rest[n] as string) : item.label, rest };
}

/** Is `n` the text of an "Other" of this form, and is it asked for: "Other" was chosen (its picker shows a label and
 *  holds no id), or the record holds words already? Undefined: an ordinary field. */
export function otherAsked(meta: EntityMeta | null, shown: string[], values: Values, labels: Record<string, string>, n: string): boolean | undefined {
  const owner = meta?.fields.find((f) => sourceOf(f)?.other === n && shown.includes(f.name));
  return owner && (!empty(values[n]) || (empty(values[owner.name]) && !!labels[owner.name]));
}

/** The "Other" fields asked for and still empty. */
export const missingWords = (meta: EntityMeta | null, shown: string[], values: Values, labels: Record<string, string>): string[] =>
  shown.filter((n) => empty(typeof values[n] === 'string' ? (values[n] as string).trim() : values[n]) && otherAsked(meta, shown, values, labels, n));

/** `byHand`: the fields whose value the person gave, not a choice. */
export type Edit = { values: Record<string, any>; labels: Record<string, string>; touched: Set<string>; byHand: Set<string> };
export const newEdit = (given: Record<string, any>): Edit => ({ values: { ...given }, labels: {}, touched: new Set(), byHand: new Set() });

/** The form after `n` takes `v`: with the shown fields its choice fills, and without the choices that depended on any
 *  of them. All are sent as edits: the server clears none by itself. The same choice again fills nothing, and one the
 *  form made by itself (`auto`) leaves what the person wrote. */
export function edited(meta: EntityMeta | null, cur: Edit, shown: string[], n: string, v: unknown, label?: string, filled: Values = {}, auto = false): Edit {
  // A suggestion fills even when its text is what was typed already; typing passes no `filled`. A part it does not have
  // empties what an earlier suggestion filled, never what the person wrote.
  const suggestion = !!sourceOf(meta?.fields.find((f) => f.name === n))?.connector;
  const fills = (k: string) => (suggestion || v !== cur.values[n]) && k !== n && shown.includes(k) && !(cur.byHand.has(k) && (auto || (suggestion && filled[k] == null)));
  const next: Values = { ...Object.fromEntries(Object.entries(filled).filter(([k]) => fills(k))), [n]: v };
  const moved = Object.keys(next).filter((k) => next[k] !== cur.values[k]);
  // the clear button (`v` null, no label): "Other"'s words go with it, so nothing of the choice is left or sent
  const words = v === null && label === '' ? otherOf(meta?.fields.find((f) => f.name === n)) : undefined;
  const cleared = [...new Set([...moved.flatMap((k) => clearedBy(meta, k, shown)), ...(words ? [words] : [])])].filter((k) => !(k in next));
  return {
    // a cleared field shows no stored label either (an edit form's label column still holds the old name)
    values: { ...cur.values, ...next, ...clearedValues(meta, v === null ? [...cleared, n] : cleared) },
    labels: { ...cur.labels, ...Object.fromEntries(cleared.map((k) => [k, ''])), ...(label === undefined ? {} : { [n]: label }) },
    touched: new Set([...cur.touched, ...Object.keys(next), ...cleared]),
    byHand: new Set([...[...cur.byHand].filter((k) => !(k in next) && !cleared.includes(k)), ...(auto ? [] : [n])]),
  };
}

/** What clearing `cleared` puts in the form: no value, and no stored label shown in its place. */
export const clearedValues = (meta: EntityMeta | null, cleared: string[]): Record<string, null> =>
  Object.fromEntries(cleared.flatMap((n) => [n, meta?.fields.find((f) => f.name === n)?.label_column].filter((k): k is string => !!k).map((k) => [k, null])));

/** The controls of the read that looks for the only option left, whatever the least text to type: two rows tell one from
 *  several. Null: the source does not ask for it, something is chosen, or nothing can fit. */
export function onlyArgs(s: Source | undefined, value: unknown, values: Values, target: EntityMeta | null): Record<string, string> | null {
  if (!s?.auto_select || !target || !empty(value)) return null;
  const base = sourceFilter(s, values, target);
  if (base === null) return null;
  return { ...(base ? { filter: JSON.stringify(base) } : {}), limit: '2' };
}
