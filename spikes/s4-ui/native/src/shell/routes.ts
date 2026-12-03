// The usager app's addresses (Expo Router, native/app/**): one path per screen-document route, so a page and a record
// are links, history entries and deep links on every platform. The mapping is the router's only knowledge of the
// documents: which pages exist, their args and the home are the server's (the compiled documents), never this file's.
//
//   page.home (the role home)        <-> /
//   page.sessions?day=2027-03-01     <-> /page.sessions?day=2027-03-01
//   page.report { id: r1, tab: x }   <-> /page.report/r1?tab=x      (the record route: `id` is the record's)
import type { Loc } from '@s4/runtime/host';

export const HOME = 'page.home';
/** The arg that names a record: the documents' row links and `on_success` routes pass it as `id`. */
export const RECORD_ARG = 'id';

const enc = encodeURIComponent;

/** The path (with its query) of a document route, as the router and a web address show it. */
export function pathFor(l: Loc): string {
  const { [RECORD_ARG]: id, ...rest } = l.args;
  const q = Object.entries(rest)
    .filter(([, v]) => v !== undefined && v !== '')
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([k, v]) => `${enc(k)}=${enc(v)}`)
    .join('&');
  const base = l.page === HOME && !id ? '/' : `/${enc(l.page)}${id ? `/${enc(id)}` : ''}`;
  return q ? `${base}?${q}` : base;
}

/** The document route of a router path (without the app's base URL) and its query; `null` for a path that is no
 *  route of the app (more than a page and a record, or an empty or hidden page name). */
export function locFor(pathname: string, query: Record<string, string | string[] | undefined>): Loc | null {
  const segs = pathname.split('/').filter((s) => s !== '');
  if (segs.length > 2) return null;
  let parts: string[];
  try {
    parts = segs.map((s) => decodeURIComponent(s));
  } catch {
    return null;
  }
  // a page is a document id; a record id may hold any character (it is encoded in its segment)
  if (parts.some((s) => s.startsWith('.')) || parts[0]?.includes('/')) return null;
  const args: Record<string, string> = {};
  for (const [k, v] of Object.entries(query)) {
    const one = Array.isArray(v) ? v[v.length - 1] : v;
    if (one !== undefined && one !== '') args[k] = one;
  }
  // the dynamic segments come back among the router's params: they are the path's, not args
  delete args.page;
  delete args[RECORD_ARG];
  if (parts.length === 0) return { page: HOME, args };
  if (parts.length === 2) args[RECORD_ARG] = parts[1];
  return { page: parts[0], args };
}
