// A weekly times page (`weekly-grid@1` over the pack's weekly windows list), not yet in a tenant: tests add it to
// oakridge's files with its query and commands, as other pages under test are added (test/directory.ts).
type Files = any;

export const WEEKLY_PAGE_ID = 'page.weekly';
export const WEEKLY_QUERY = 'q.weekly.list';
export const WEEKLY = { entity: 'availability', create: 'availability.create', remove: 'availability.archive' };

export const GRID = {
  type: 'block',
  id: 'week',
  block: 'weekly-grid@1',
  props: {
    query: WEEKLY_QUERY,
    args: { 'f.party_id': 'params.party' },
    title: 'Weekly times',
    fields: { day: 'weekday', start: 'start_minute', end: 'end_minute' },
    days: ['mon', 'tue', 'wed', 'thu', 'fri'],
    hours: { from: 8, to: 12 },
    step: 30,
    create: { command: WEEKLY.create, values: { party_id: 'params.party', site_id: 'params.site', kind: "'available'", valid_from: 'today' } },
    remove: { command: WEEKLY.remove },
  },
};

/** Adds the page, its query and its two commands; `roles` may read the query and run `commands`. */
export function addWeeklyPage(files: Files, roles: string[] = ['manager'], commands: string[] = [WEEKLY.create, WEEKLY.remove]) {
  files.tenant.queries[WEEKLY_QUERY] = { entity: WEEKLY.entity, kind: 'list', fields: ['id', 'party_id', 'weekday', 'start_minute', 'end_minute'], args: { limit: '100' } };
  files.tenant.commands.push(WEEKLY.create, WEEKLY.remove);
  for (const r of roles) {
    files.cedar.roles[r].queries.push(WEEKLY_QUERY);
    files.cedar.roles[r].commands.push(...commands);
  }
  files.pages[WEEKLY_PAGE_ID] = { format: 'ui/1', id: WEEKLY_PAGE_ID, route: '/weekly', title: 'Weekly times', layout: { type: 'stack', id: 'root', children: [structuredClone(GRID)] } };
  return files;
}
