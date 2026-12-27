// A family's page, and the one-off session of a tutor (k-page-calls-family), not a page of the fixtures: the tests add it to oakridge's files. The child's
// record is the pack's (`entity` and `kind` fixed by the page); the meetings come from a query of kind `bookings`.
export const FAMILY_CALLS = ['children.add', 'bookings.book', 'bookings.cancel', 'pairs.plan_session'] as const;
export const MEETINGS = 'q.meetings.open';

export function addFamilyPage(files: any, role = 'tutor') {
  const t = files.tenant;
  t.calls = [...t.calls, ...FAMILY_CALLS];
  t.queries[MEETINGS] = { entity: 'occurrence', kind: 'bookings', fields: ['id', 'title', 'starts_at', 'places_left', 'booked'] };
  const r = files.cedar.roles[role];
  r.calls = [...(r.calls ?? []), ...FAMILY_CALLS];
  r.queries = [...r.queries, MEETINGS];
  const back = { route: 'page.family' };
  const action = (call: string, param: string, show_if: string) => ({ call, form: { route: 'page.family', args: { [param]: 'row.id' } }, label: { t: `call.${call}` }, show_if });
  const drawer = (id: string, call: string, param: string) => ({
    type: 'region',
    id,
    label: { t: `call.${call}` },
    drawer: { open_on: param, close: back },
    children: [{ type: 'block', id: `${id}_form`, block: 'route-form@1', props: { call, args: { id: `params.${param}` }, on_success: back } }],
  });
  files.pages['page.family'] = {
    format: 'ui/1',
    id: 'page.family',
    route: '/family',
    title: { t: 'call.children.add' },
    params: { book: { type: 'string' }, give: { type: 'string' } },
    layout: {
      type: 'stack',
      id: 'root',
      children: [
        { type: 'block', id: 'child', block: 'route-form@2', props: { call: 'children.add', inputs: ['first_name', 'last_name', 'birth_date'], values: { entity: "'individual'", kind: "'learner'" } } },
        {
          type: 'block',
          id: 'meetings',
          block: 'table@2',
          props: { query: MEETINGS, columns: ['title', 'starts_at', 'places_left'], row_actions: [action('bookings.book', 'book', '!row.booked'), action('bookings.cancel', 'give', 'row.booked')] },
        },
        { type: 'block', id: 'plan', block: 'route-form@1', props: { call: 'pairs.plan_session', args: { id: "'e1'" } } },
        drawer('booking', 'bookings.book', 'book'),
        drawer('giving', 'bookings.cancel', 'give'),
      ],
    },
  };
  return files;
}
