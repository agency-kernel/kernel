// ds-paging-web: a list's controls in the page's address, so Back, a reload or a link to the list opens it at the same
// page, sort, filters and page size. Each control is one part of the hash, named `<list>.<control>`
// (`#/page.learners?list.page=3&list.sort=-created_at&list.f.status=active`): a page's own parameters never have a dot,
// so the two are told apart, and the page (its reads, its drawers) never sees a list's. The page is 1-based there, as
// the reader sees it. What a person typed (the search, a text filter) is often somebody's name: it stays in this tab's
// history entry (`history.state`), which Back and a reload give again, and never in an address that is copied,
// bookmarked or kept in the browser's history. Such a control is named `~<control>` here (`isTyped`). The entry says
// whose it is (the agency and the person, as the session's memory does): the next person in the tab gets none of it.
import type { FieldMeta } from './records.ts';
import type { Remembered } from './remember.ts';

/** Every list's controls in the address, by list (node id). */
export type AddressLists = Record<string, Remembered>;

/** A page's address for its lists: read one's controls (null: the list was never shown at it), write what it shows now. */
export type ListAddress = { read(list: string): Remembered | null; write(list: string, v: Remembered): void };

const STATE_KEY = 's4.lists';
const isTyped = (k: string) => k.startsWith('~');

/** The values a field of a type takes from a control, never from typed text. */
const PICKED: Record<string, RegExp> = {
  bool: /^(true|false)$/,
  date: /^\d{4}-\d\d-\d\d$/,
  timestamp: /^\d{4}-\d\d-\d\d(T[\d:.]+(Z|[+-]\d\d:\d\d)?)?$/,
  uuid: /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i,
};
/** Is a filter's value one the page offered (an option, a state, yes or no, a record, a date, a number), not typed text?
 *  The field's type says so, never how the text looks: a date typed in a text field may be a birth date. */
function offered(meta: Offers | null, field: string, v: unknown): boolean {
  if (v === undefined || v === null || typeof v === 'boolean' || typeof v === 'number') return true;
  const f = meta?.fields.find((x) => x.name === field);
  const options = [...(f?.options ?? []), ...(meta?.status_field === field ? meta.states : [])];
  return typeof v === 'string' && (PICKED[f?.type ?? '']?.test(v) || options.some((o) => o.value === v));
}
type Offers = { fields: Pick<FieldMeta, 'name' | 'type' | 'options'>[]; states: { value: string }[]; status_field?: string | null };

const SPAN = /^(today|(this|last|next)_[a-z0-9_]+)$/;
/** Every term of a page filter (JSON) has a value the page offered. A key not known here counts as typed. */
function filterOffered(meta: Offers | null, n: unknown): boolean {
  if (Array.isArray(n)) return n.every((x) => filterOffered(meta, x));
  if (!n || typeof n !== 'object') return false;
  const { field, op: _op, span, n: count, values, value, from, to, ...rest } = n as Record<string, unknown>;
  if (typeof field !== 'string') return Object.entries(n).every(([k, x]) => ['and', 'or', 'not'].includes(k) && filterOffered(meta, x));
  return Object.keys(rest).length === 0 && (span === undefined || SPAN.test(String(span))) && (count === undefined || !Number.isNaN(Number(count)))
    && [value, from, to, ...(Array.isArray(values) ? values : [values])].every((v) => offered(meta, field, v));
}

/** A list's controls as the address takes them: the typed ones named `~<control>`, as is every one not known to be offered. */
export function markTyped(v: Remembered, meta: Offers | null): Remembered {
  const typed = (k: string, x: string) => {
    if (k.startsWith('f.')) return !offered(meta, k.slice(2), x);
    if (k !== 'pf') return k === 'q';
    try {
      return !filterOffered(meta, JSON.parse(x));
    } catch {
      return true;
    }
  };
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [x && typed(k, x) ? `~${k}` : k, x]));
}
/** The controls by their own names again. */
export const plainNames = (v: Remembered): Remembered => Object.fromEntries(Object.entries(v).map(([k, x]) => [isTyped(k) ? k.slice(1) : k, x]));

/** The hash parameters split into the page's own and its lists'. */
export function splitLists(params: Iterable<[string, string]>): { args: Record<string, string>; lists: AddressLists } {
  const args: [string, string][] = [];
  const lists = new Map<string, [string, string][]>();
  for (const [k, v] of params) {
    const dot = k.indexOf('.');
    if (dot <= 0) args.push([k, v]);
    else lists.set(k.slice(0, dot), [...(lists.get(k.slice(0, dot)) ?? []), [k.slice(dot + 1), v]]);
  }
  return { args: Object.fromEntries(args), lists: Object.fromEntries([...lists].map(([l, vs]) => [l, Object.fromEntries(vs)])) };
}

/** The lists' controls as hash parameters; what was typed is left out (it goes to `typedState`). */
export function listParams(lists: AddressLists): [string, string][] {
  return Object.entries(lists).flatMap(([l, vs]) =>
    Object.entries(vs).filter(([k, v]) => !isTyped(k) && v !== '').map(([k, v]): [string, string] => [`${l}.${k}`, v]),
  );
}

/** The tab's history entry with what `owner` typed in each list shown at it (nothing typed: `{}`), whatever else it
 *  holds kept. */
export function typedState(state: unknown, lists: AddressLists, owner: string): Record<string, unknown> | null {
  const { [STATE_KEY]: _, ...rest } = (state && typeof state === 'object' ? state : {}) as Record<string, unknown>;
  const typed = Object.entries(lists).map(([l, v]) => [l, Object.fromEntries(Object.entries(v).filter(([k, x]) => isTyped(k) && x !== ''))]);
  const out = typed.length ? { ...rest, [STATE_KEY]: { owner, lists: Object.fromEntries(typed) } } : rest;
  return Object.keys(out).length ? out : null;
}

/** The address's lists with what their history entry holds for `owner`, nothing of another person's; a list shown there
 *  at its first state is there too, empty. */
export function withTyped(lists: AddressLists, state: unknown, owner: string): AddressLists {
  const kept = (state as Record<string, { owner?: unknown; lists?: unknown } | undefined> | null)?.[STATE_KEY];
  const typed = kept?.lists;
  if (kept?.owner !== owner || !typed || typeof typed !== 'object') return lists;
  const out = { ...lists };
  for (const [l, v] of Object.entries(typed)) if (v && typeof v === 'object') out[l] = { ...out[l], ...v };
  return out;
}

/** What a list writes and reads back: its controls that are set, in one order (told apart by this text). */
export function addressKey(v: Remembered | null): string {
  return JSON.stringify(Object.entries(v ?? {}).filter(([, x]) => x !== '').sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
}
