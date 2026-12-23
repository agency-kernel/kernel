// A text the agency keeps short (a pupil's surname; the metadata's `shorten`, read from the tenant's settings): what a
// form says about it. Display only: the server cuts the text on every write, whatever the form sent, and the form
// never cuts it itself, or it would take back a letter staff added to tell two pupils apart.

/** The metadata of a shortened field: records matching `when` whose `by` values are in `values` keep `letters`; a create
 *  that leaves `by` out gets `by_default`. */
export type Shorten = { when: Record<string, string>; by: string; by_default?: string | null; values: string[]; letters: number; mixed: boolean; with: string[] };

export type ShortenHint = { key: 'form.shortened' | 'form.shortened_before'; text: string; params: Record<string, string> };

function isShort(s: Shorten, row: Record<string, unknown>, unset?: string | null): boolean {
  if (!Object.entries(s.when).every(([f, v]) => row[f] === v)) return false;
  const held = Array.isArray(row[s.by]) ? (row[s.by] as unknown[]).map(String) : row[s.by] ? [String(row[s.by])] : unset ? [unset] : [];
  const listed = held.filter((v) => s.values.includes(v)).length;
  return listed > 0 && (listed === held.length || s.mixed);
}

/**
 * The help text under a shortened field, or null: the letters kept while the form's values say it is shortened; or,
 * when the stored record was short and the form's values no longer are, that the text may be cut (a full name is never
 * rebuilt from a short one), until the user has typed another. `stored`: the record edited, `{}` while it loads; none on
 * a create, where an empty `by` is read as its default, as the server does.
 */
export function shortenHint(m: { name: string; shorten?: Shorten | null } | undefined, values: Record<string, unknown>, stored?: Record<string, unknown>, hidden: ReadonlySet<string> = new Set()): ShortenHint | null {
  const s = m?.shorten;
  if (!s) return null;
  // A create does not send a field that is not drawn (`show_if`), so the server does not read it either.
  const sent = stored ? values : Object.fromEntries(Object.entries(values).filter(([f]) => !hidden.has(f)));
  const row: Record<string, unknown> = { ...stored, ...sent };
  if (isShort(s, row, stored ? null : s.by_default)) return { key: 'form.shortened', text: 'Of a name you enter, only the first {letters} letters are kept. If two people then show the same name, you may add one letter at a time.', params: { letters: String(s.letters) } };
  if (stored && isShort(s, stored) && row[m.name] === stored[m.name]) return { key: 'form.shortened_before', text: 'This may hold only the first letters: check that none is missing.', params: {} };
  return null;
}
