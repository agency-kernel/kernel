// The session create dialog (E1a), not yet on the sessions page: the tests add it to oakridge's files. A "New session"
// button on the list opens a drawer with two forms: one session (`occurrences.create`, `POST /v1/occurrences`) and a
// series (`series.create`, `POST /v1/series`). Site and room pick from records queries; the tutor and the learner (a
// person: a learner record is not a person) pick from the people directory (`addDirectoryQueries`: the server's records
// list of people, which the tests answer from test/people-fixture.ts). The period picks from the records list of
// periods (G17: periods are on the records edge, read by every member of the agency).
import { loadCalls } from '@s4/compiler';
import { PEOPLE_ENTITY } from './people-fixture.ts';

type Files = any;

export const CREATE_CALLS = ['occurrences.create', 'series.create'] as const;

/** The people directory's queries, one per kind a page lists (Cedar decides each like any query). */
export const DIRECTORY_QUERIES = { tutor: 'q.people.tutors', learner: 'q.people.learners', staff: 'q.people.staff' } as const;

/** Declares the directory queries and grants them to `roles` (default: none). */
export function addDirectoryQueries(files: Files, roles: string[] = []) {
  // the records list of people (kernel#36), active ones of one kind, by name
  for (const [kind, id] of Object.entries(DIRECTORY_QUERIES))
    files.tenant.queries[id] = { entity: PEOPLE_ENTITY, kind: 'directory', fields: ['id', 'display_name', 'kind', 'site'], args: { 'f.kind': kind, 'f.status': 'active', sort: 'display_name' } };
  for (const role of roles) {
    const r = files.cedar.roles[role];
    r.queries = [...new Set([...r.queries, ...Object.values(DIRECTORY_QUERIES)])];
  }
  return files;
}

/** Which create input picks from which directory kind (`kind` narrows the list; it is not access). */
export const PICKERS = { provider_id: 'tutor', beneficiary_id: 'learner' } as const;

export function addSessionCreate(files: Files, opts: { roles?: string[]; calls?: Record<string, { input: { name: string }[] }> } = {}) {
  const t = files.tenant;
  t.queries['q.classrooms.list'] = { entity: 'classroom', kind: 'list', fields: ['id', 'name', 'site_id'], args: { limit: '100' } };
  t.queries['q.periods.list'] = { entity: 'period', kind: 'list', fields: ['id', 'name', 'starts_on', 'ends_on'], args: { sort: 'starts_on', limit: '100' } };
  t.calls = [...new Set([...(t.calls ?? []), ...CREATE_CALLS])];
  const roles = opts.roles ?? ['coordinator'];
  addDirectoryQueries(files, roles);
  for (const role of roles) {
    const r = files.cedar.roles[role];
    r.queries = [...new Set([...r.queries, 'q.classrooms.list', 'q.periods.list'])];
    r.calls = [...new Set([...(r.calls ?? []), ...CREATE_CALLS])];
  }
  const sources: Record<string, { query: string; value: string; label: string }> = {
    site_id: { query: 'q.org_units.list', value: 'id', label: 'name' },
    classroom_id: { query: 'q.classrooms.list', value: 'id', label: 'name' },
    ...Object.fromEntries(Object.entries(PICKERS).map(([input, kind]) => [input, { query: DIRECTORY_QUERIES[kind], value: 'id', label: 'display_name' }])),
    period_id: { query: 'q.periods.list', value: 'id', label: 'name' },
  };
  const page = files.pages['page.sessions'];
  const kids = page.layout.children;
  kids.find((n: any) => n.id === 'list').props.create = { route: 'page.sessions', args: { new: '"1"' }, call: 'occurrences.create' };
  // a form gets a source only for an input its route takes
  const calls = opts.calls ?? loadCalls();
  const inputsOf = (call: string) => new Set((calls[call]?.input ?? []).map((i) => i.name));
  const form = (id: string, call: string) => ({
    type: 'block',
    id,
    block: 'route-form@1',
    props: { call, sources: Object.fromEntries(Object.entries(sources).filter(([k]) => inputsOf(call).has(k))), conflict_link: { route: 'page.sessions', args: { id: 'conflict.id' } } },
  });
  kids.push({
    type: 'region',
    id: 'creator',
    label: { t: 'call.occurrences.create' },
    drawer: { open_on: 'new', close: { route: 'page.sessions' } },
    children: [
      {
        type: 'tabs',
        id: 'creator_tabs',
        tabs: [
          { id: 'one', label: { t: 'call.occurrences.create' }, children: [form('session_form', 'occurrences.create')] },
          { id: 'series', label: { t: 'call.series.create' }, children: [form('new_series_form', 'series.create')] },
        ],
      },
    ],
  });
  return files;
}
