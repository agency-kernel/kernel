// k-list-refresh: what a refresh action may read again.
/** k-list-refresh: whether a block's props name a declared query anywhere (its list, a card's rows, a count): what a
 *  refresh action reads again. */
export function readsQuery(v: unknown, queries: Record<string, unknown>): boolean {
  if (typeof v === 'string') return Object.hasOwn(queries, v);
  if (Array.isArray(v)) return v.some((x) => readsQuery(x, queries));
  return !!v && typeof v === 'object' && Object.values(v).some((x) => readsQuery(x, queries));
}
