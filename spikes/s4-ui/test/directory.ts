// The staff directory page (`directory@1` over the people directory query), not yet in a tenant: the tests add it to
// oakridge's files, as the session create dialog is added. The query reads the server's records list of people
// (runtime/src/people.ts); the tests answer it from test/people-fixture.ts.
import { addDirectoryQueries, DIRECTORY_QUERIES } from './session-create.ts';

type Files = any;

export const DIRECTORY_PAGE_ID = 'page.directory';

/** Adds the staff directory page and a nav item to it; `roles` may read the directory queries. */
export function addDirectoryPage(files: Files, roles: string[] = ['coordinator']) {
  addDirectoryQueries(files, roles);
  files.pages[DIRECTORY_PAGE_ID] = {
    format: 'ui/1',
    id: DIRECTORY_PAGE_ID,
    route: '/directory',
    title: { t: 'directory.title' },
    layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'staff', block: 'directory@1', props: { query: DIRECTORY_QUERIES.staff } }] },
  };
  files.navigation.items.push({ id: 'directory', label: { t: 'directory.title' }, icon: 'users', route: DIRECTORY_PAGE_ID });
  return files;
}
