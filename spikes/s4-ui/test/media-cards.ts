// A media page (`media-card@1` over the pack's media items), not yet in a tenant: tests add it to oakridge's files
// with its query, as other pages under test are added (test/weekly-grid.ts).
type Files = any;

export const MEDIA_PAGE_ID = 'page.media';
export const MEDIA_QUERY = 'q.media.list';
export const MEDIA_HOST = 'media.example.test';

export const MEDIA_NODE = {
  type: 'block',
  id: 'media',
  block: 'media-card@1',
  props: {
    query: MEDIA_QUERY,
    title: 'Media',
    fields: { url: 'url', picture: 'picture', caption: 'name', kind: 'kind', status: 'status' },
    video_kinds: ['video'],
    hosts: [MEDIA_HOST],
    asset_base: 'assets/',
  },
};

/** Adds the page and its query; `roles` may read the query. */
export function addMediaPage(files: Files, roles: string[] = ['manager']) {
  files.tenant.queries[MEDIA_QUERY] = { entity: 'media_item', kind: 'list', fields: ['id', 'name', 'url', 'picture', 'kind', 'status'], args: { limit: '100', sort: 'sort_order' } };
  for (const r of roles) files.cedar.roles[r].queries.push(MEDIA_QUERY);
  files.pages[MEDIA_PAGE_ID] = { format: 'ui/1', id: MEDIA_PAGE_ID, route: '/media', title: 'Media', layout: { type: 'stack', id: 'root', children: [structuredClone(MEDIA_NODE)] } };
  return files;
}
