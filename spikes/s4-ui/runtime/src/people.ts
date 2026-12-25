// The people directory: who a picker or the staff directory may show. The server serves it as a generic records list
// (kernel#36: `GET /v1/records/<entity>?q=&f.<field>=<value>&sort=`, rows with `first_name`, `last_name`,
// `display_name`, `kind`, `site_label`; the caller's Cedar residual decides who is in it). The entity, the fixed
// filters (a kind, a status) and the sort are the directory query's, in the tenant config: no pack name lives here.
//
// The records API reads it through `routeTransport` unless its caller injects another transport (the tests inject the
// fixture's, test/people-fixture.ts): no fixture ships in a build, so a build never offers people the server did not
// answer.
//
// Nothing here infers who else exists: one row more than the page is asked for and its presence alone says that
// another page follows, so no total (which could count rows the reader may not see) is ever read; a hidden count is
// dropped, and every refusal (unknown, hidden, not allowed, unreachable) reads the same. A person's `kind` narrows a
// list and is shown as a tag; it is not access (Cedar decides the query, the server's residual the rows).
import { fetchRetrying } from './retry.ts';
import type { ReasonCode } from '@s4/schema';

/** One person the directory shows. `site` is the label of their site, when the reader may see it. `actor_id` is the
 *  user id the person is linked to (G16: what a people picker sends), present only when the row carries one. */
export type Person = { id: string; display_name: string; kind: string; site: string | null; actor_id?: string };
/** What a directory read asks: the records list (`entity`), its fixed equality filters, the fields that must not be
 *  empty (`present`: the kernel's `is_not_empty`) and sort (the query's), the text typed and a page. */
export type PeopleQuery = { entity: string; filters?: Record<string, string>; present?: string[]; sort?: string; q?: string; offset?: number; limit?: number };
/** One page of the answer: the people on it, and whether another page follows. Never how many there are. */
export type PeoplePage = { items: Person[]; more: boolean };
export type PeopleAnswer = { ok: true; page: PeoplePage } | { ok: false; error: ReasonCode };
/** How a directory page is fetched: its raw answer (a records list), or a throw for any refusal. */
/** `headers`: more headers of the call (the agency's `x-tenant`, records.ts). */
export type DirectoryTransport = (base: string, token: string, query: PeopleQuery, headers?: Record<string, string>) => Promise<unknown>;

/** Fields a directory query may declare (the columns of a person). */
export const DIRECTORY_FIELDS = ['id', 'display_name', 'kind', 'site', 'actor_id'] as const;
/** The link fields of a person: the user id the rest of the pack names people by (lesson ia-1). A people picker on a
 *  person field sends one of these, never the directory's own `id`. */
export const DIRECTORY_LINK_FIELDS = ['actor_id'] as const;
/** Whether a directory query may fix an argument: equality filters (`f.<field>`), a field that must not be empty
 *  (`is_not_empty.<field>: "true"`), the sort, the page size. The text and the page come from the reader. */
export const directoryArg = (k: string) => k === 'sort' || k === 'limit' || /^(f|is_not_empty)\.[a-z][a-z0-9_]*$/.test(k);
/** The fields a directory query's arguments ask to be non-empty (`is_not_empty.<field>: "true"`). */
export const presentOf = (args: Record<string, string>): string[] =>
  Object.entries(args).flatMap(([k, v]) => (k.startsWith('is_not_empty.') && v === 'true' ? [k.slice('is_not_empty.'.length)] : []));
export const DIRECTORY_PAGE = 20;
/** The most a single read returns; past it, the reader narrows the search. */
export const DIRECTORY_MAX_PAGE = 100;

/** Every refusal of the directory reads as this one: a picker or list never says whether someone is unknown or hidden. */
export const DIRECTORY_REFUSED: ReasonCode = { code: 'directory.unavailable', params: {} };

/** The server's route (kernel#36): the records list of the query's entity, its filters and sort. */
export const routeTransport: DirectoryTransport = async (base, token, query, headers = {}) => {
  const p = new URLSearchParams();
  if (query.q) p.set('q', query.q);
  for (const [k, v] of Object.entries(query.filters ?? {})) p.set(`f.${k}`, v);
  // a non-empty field is a term of the kernel's typed filter, ANDed with the `f.` equalities (docs/filters.md)
  if (query.present?.length) p.set('filter', JSON.stringify({ and: query.present.map((field) => ({ field, op: 'is_not_empty' })) }));
  if (query.sort) p.set('sort', query.sort);
  p.set('offset', String(query.offset ?? 0));
  p.set('limit', String(query.limit ?? DIRECTORY_PAGE));
  const r = await fetchRetrying(`${base}/v1/records/${encodeURIComponent(query.entity)}?${p}`, { headers: { authorization: `Bearer ${token}`, ...headers } });
  if (!r.ok) throw new Error(String(r.status));
  return r.json();
};

/** A text value of the answer, else null. */
const text = (v: unknown): string | null => (typeof v === 'string' && v.trim() !== '' ? v : null);

/** A person as the UI may use it, from one row of the answer, or null for a malformed row. */
export function personOf(x: any): Person | null {
  const id = text(x?.id);
  const name = text(x?.display_name) ?? ([text(x?.first_name), text(x?.last_name)].filter(Boolean).join(' ') || null);
  if (!id || !name) return null;
  const actor = text(x.actor_id);
  return { id, display_name: name, kind: text(x.kind) ?? '', site: text(x.site_label), ...(actor ? { actor_id: actor } : {}) };
}

/** The answer to a read of `limit + 1` rows as the UI may use it: the first `limit` well-formed people, and whether a
 *  row beyond them came back. Nothing else of the answer is read (no total, no hidden count). */
export function pageOf(raw: unknown, limit: number): PeoplePage {
  const rows = Array.isArray((raw as any)?.items) ? ((raw as any).items as unknown[]) : [];
  return { items: rows.slice(0, limit).flatMap((x) => personOf(x) ?? []), more: rows.length > limit };
}

/** Reads one page of the directory through `transport`. Every failure is the same refusal (see `DIRECTORY_REFUSED`). */
export async function peopleDirectory(base: string, token: string, query: PeopleQuery, transport: DirectoryTransport = routeTransport, headers: Record<string, string> = {}): Promise<PeopleAnswer> {
  const limit = Math.min(Math.max(1, Math.trunc(Number(query.limit) || DIRECTORY_PAGE)), DIRECTORY_MAX_PAGE);
  const offset = Math.max(0, Math.trunc(Number(query.offset) || 0));
  try {
    // one row more than the page: its presence alone says that another page follows
    const raw = await transport(base, token, { ...query, q: query.q?.trim() || undefined, offset, limit: limit + 1 }, headers);
    return { ok: true, page: pageOf(raw, limit) };
  } catch {
    return { ok: false, error: DIRECTORY_REFUSED };
  }
}
