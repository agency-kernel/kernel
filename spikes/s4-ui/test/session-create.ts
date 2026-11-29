// The session create dialog (E1a), not yet on the sessions page: the tests add it to oakridge's files. A "New session"
// button on the list opens a drawer with two forms: one session (`occurrences.create`, `POST /v1/occurrences`) and a
// series (`series.create`, `POST /v1/series`). Site and room pick from records queries. The tutor, learner and period
// pickers wait for the server's people directory and periods queries (a learner record is not a person, so the
// learner list is no stand-in for `beneficiary_id`); `standIns` gives them placeholder queries in the e2e tests only,
// where the mocked API answers whatever the form posts.
type Files = any;

export const CREATE_CALLS = ['occurrences.create', 'series.create'] as const;

export function addSessionCreate(files: Files, opts: { standIns?: boolean; roles?: string[] } = {}) {
  const t = files.tenant;
  t.queries['q.classrooms.list'] = { entity: 'classroom', kind: 'list', fields: ['id', 'name', 'site_id'], args: { limit: '100' } };
  t.calls = [...new Set([...(t.calls ?? []), ...CREATE_CALLS])];
  for (const role of opts.roles ?? ['coordinator']) {
    const r = files.cedar.roles[role];
    r.queries = [...new Set([...r.queries, 'q.classrooms.list'])];
    r.calls = [...new Set([...(r.calls ?? []), ...CREATE_CALLS])];
  }
  const sources: Record<string, { query: string; value: string; label: string }> = {
    site_id: { query: 'q.org_units.list', value: 'id', label: 'name' },
    classroom_id: { query: 'q.classrooms.list', value: 'id', label: 'name' },
    ...(opts.standIns
      ? {
          provider_id: { query: 'q.learners.list', value: 'id', label: 'last_name' },
          beneficiary_id: { query: 'q.learners.list', value: 'id', label: 'last_name' },
          period_id: { query: 'q.cohorts.list', value: 'id', label: 'name' },
        }
      : {}),
  };
  const page = files.pages['page.sessions'];
  const kids = page.layout.children;
  kids.find((n: any) => n.id === 'list').props.create = { route: 'page.sessions', args: { new: '"1"' }, call: 'occurrences.create' };
  const form = (id: string, call: string) => ({
    type: 'block',
    id,
    block: 'route-form@1',
    props: { call, sources: Object.fromEntries(Object.entries(sources).filter(([k]) => k !== 'period_id' || call === 'series.create')), conflict_link: { route: 'page.sessions', args: { id: 'conflict.id' } } },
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
