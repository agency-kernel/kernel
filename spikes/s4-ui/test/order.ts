// A display-order page (`order@1` over the pack's programmes), not yet in a tenant: tests add it to oakridge's files
// with its query and update command, as other pages under test are added (test/weekly-grid.ts).
type Files = any;

export const ORDER_PAGE_ID = 'page.order';
export const ORDER_QUERY = 'q.order.list';
export const ORDER = { entity: 'programme', edit: 'programme.update' };

export const ORDER_NODE = {
  type: 'block',
  id: 'order',
  block: 'order@1',
  props: {
    query: ORDER_QUERY,
    title: 'Programmes',
    fields: { label: 'label', order: 'sort_order' },
    edit: { command: ORDER.edit },
    highlight: 'params.created',
  },
};

/** Adds the page, its query and its update command; `roles` may read the query and run `commands`. */
export function addOrderPage(files: Files, roles: string[] = ['manager'], commands: string[] = [ORDER.edit]) {
  files.tenant.queries[ORDER_QUERY] = { entity: ORDER.entity, kind: 'list', fields: ['id', 'label', 'sort_order'], args: { limit: '200', sort: 'sort_order' } };
  if (!files.tenant.commands.includes(ORDER.edit)) files.tenant.commands.push(ORDER.edit);
  for (const r of roles) {
    files.cedar.roles[r].queries.push(ORDER_QUERY);
    files.cedar.roles[r].commands.push(...commands);
  }
  files.pages[ORDER_PAGE_ID] = { format: 'ui/1', id: ORDER_PAGE_ID, route: '/order', title: 'Programmes', params: { created: { type: 'ref<programme>' } }, layout: { type: 'stack', id: 'root', children: [structuredClone(ORDER_NODE)] } };
  return files;
}
