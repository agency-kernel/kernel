// The people directory's test fixture (fixtures/directory/people.json), answered the way the server's records list
// does (kernel#36): for its own entity only (any other is refused like an unknown list), each word in the first or
// last name, each filter by equality, sorted, paged, with the list's total and a hidden count as a careless server might
// add. Unit tests inject `fixtureTransport` into the records API; browser tests serve `fixtureAnswer` on the route.
// Never imported by the runtime: no build ships these people.
import fixture from '../fixtures/directory/people.json' with { type: 'json' };
import type { DirectoryTransport, PeopleQuery } from '@s4/runtime';

/** The entity the fixture answers for. */
export const PEOPLE_ENTITY = fixture.entity;

/**
 * The list contract of the people blueprint as kernel#36 declares it (`packs/tutoring/blueprints/individual.yaml`),
 * added to a loaded core only while the pack does not serve it yet: once it does, the pack's own contract is used.
 */
export function withPeopleContract<C extends { records?: Record<string, any> }>(core: C): C {
  core.records ??= {};
  const f = (type: string, ref: string | null = null, options: string[] = []) => ({ options, type, nullable: false, ref });
  core.records[PEOPLE_ENTITY] ??= {
    served: true,
    fields: { id: f('uuid'), site_id: f('uuid', 'org_unit'), first_name: f('text'), last_name: f('text'), kind: f('text', null, ['tutor', 'learner', 'guardian', 'staff']), status: f('text', null, ['active', 'archived']), created_at: f('timestamp') },
    read: ['site_label', 'display_name'],
    display: ['first_name', 'last_name'],
    create: ['site_id', 'first_name', 'last_name', 'kind'],
    update: ['site_id', 'first_name', 'last_name', 'kind', 'status'],
    commands: {},
    states: [],
    status_field: null,
    list: { search: ['first_name', 'last_name'], filter: ['kind', 'site_id', 'status', 'created_at'], sort: ['last_name', 'first_name', 'display_name', 'site_label', 'kind', 'created_at'] },
    operators: { site_id: ['eq', 'in', 'not_in'], kind: ['eq', 'in', 'not_in'], status: ['eq', 'in', 'not_in'], first_name: ['contains'], last_name: ['contains'], created_at: ['range', 'relative'] },
  };
  return core;
}

/** The fixture's answer to one read, or null for a list it does not hold (the route answers 404). */
export function fixtureAnswer(query: PeopleQuery): { items: any[]; total: number; hidden: number; can: { create: boolean } } | null {
  if (query.entity !== fixture.entity) return null;
  // each word of the search is in the first or the last name, as the server reads it (a full name finds its person)
  const words = (query.q ?? '').trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  const has = (v: unknown, w: string) => typeof v === 'string' && v.toLocaleLowerCase().includes(w);
  const key = query.sort?.replace(/^-/, '');
  const dir = query.sort?.startsWith('-') ? -1 : 1;
  const all = (fixture.items as any[])
    .filter((x) => Object.entries(query.filters ?? {}).every(([k, v]) => String(x[k]) === v) && (query.present ?? []).every((k) => x[k] != null && x[k] !== '') && words.every((w) => has(x.first_name, w) || has(x.last_name, w)))
    .sort((a, b) => (key ? String(a[key] ?? '').localeCompare(String(b[key] ?? '')) * dir : 0));
  const offset = query.offset ?? 0;
  const limit = query.limit ?? 20;
  return { items: all.slice(offset, offset + limit), total: all.length + fixture.hidden, hidden: fixture.hidden, can: { create: false } };
}

/** The read of a route URL's query string (`q`, `f.<field>`, the `is_not_empty` terms of `filter`, `sort`, `offset`,
 *  `limit`) for `entity`. */
export function queryOfUrl(entity: string, params: URLSearchParams): PeopleQuery {
  const filters: Record<string, string> = {};
  for (const [k, v] of params) if (k.startsWith('f.')) filters[k.slice(2)] = v;
  const terms: any[] = params.has('filter') ? (JSON.parse(params.get('filter')!).and ?? []) : [];
  const present = terms.filter((t) => t.op === 'is_not_empty').map((t) => String(t.field));
  return { entity, filters, ...(present.length ? { present } : {}), sort: params.get('sort') ?? undefined, q: params.get('q') ?? undefined, offset: Number(params.get('offset') ?? 0), limit: Number(params.get('limit') ?? 20) };
}

/** The fixture as the records API's directory transport (a list it does not hold is refused). */
export const fixtureTransport: DirectoryTransport = async (_base, _token, query) => {
  const a = fixtureAnswer(query);
  if (!a) throw new Error('404');
  return a;
};
