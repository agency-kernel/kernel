// G16 (renderer half of kernel c2be527): a people picker on a uuid person field with no ref (here the learner
// record's `person_id`) lists linked people from the directory and sends the chosen person's `actor_id`, never the
// directory's own id. The documents are compiled here and served with page.route, the records API mocked, the people
// list answered from the directory fixture (test/people-fixture.ts).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { fixtureAnswer, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const LINKED = 'q.people.linked_learners';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[LINKED] = {
    entity: PEOPLE_ENTITY,
    kind: 'directory',
    fields: ['id', 'display_name', 'actor_id'],
    args: { 'f.kind': 'learner', 'f.status': 'active', 'is_not_empty.actor_id': 'true', sort: 'display_name' },
  };
  files.cedar.roles.manager.queries.push(LINKED);
  // the create form picks the person; no site to pick (the mock takes the write as it is)
  const form = (n: any): any => (Array.isArray(n) ? n.map(form).find(Boolean) : n && typeof n === 'object' ? (n.id === 'new_form' ? n : Object.values(n).map(form).find(Boolean)) : undefined);
  const f = form(files.pages['page.learners']);
  for (const g of f.props.layout) g.fields = g.fields.filter((x: any) => (typeof x === 'string' ? x : x.field) !== 'site_id');
  f.props.layout[0].fields.push({ field: 'person_id', picker: { query: LINKED, send: 'actor_id' } });
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: any[] = [];
  const peopleReads: URLSearchParams[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      if (!dry) posts.push(body);
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'p9', ...body } } : { id: 'p9', ...body });
    }
    if (kind === 'records' && entity === PEOPLE_ENTITY && !id) {
      peopleReads.push(u.searchParams);
      // a careless server: one unlinked person slips past the is_not_empty filter; the picker must not offer them
      const a = fixtureAnswer(queryOfUrl(entity, u.searchParams))!;
      return json(route, 200, { ...a, items: [...a.items, { id: '00000000-0000-4000-8000-00000000b009', first_name: 'Ula', last_name: 'Unlinked', display_name: 'Ula Unlinked', kind: 'learner', status: 'active', site_label: 'North site' }] });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return { posts, peopleReads };
}

test('G16: a people picker lists linked people only and sends the chosen person\'s actor_id', async ({ page }) => {
  const { posts, peopleReads } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  await form.getByLabel('First name').fill('Gia');
  await form.getByLabel('Last name').fill('Learner');
  const picker = form.locator('#new_form-person_id');
  await picker.click();
  await picker.fill('Learner');
  const options = form.locator('.ref-options [role="option"]');
  // Finn and Gia are linked; Hal (filtered by the server) and Ula (answered anyway) have no actor_id
  await expect(options, 'an unlinked person is never offered').toHaveText(['Finn Learner', 'Gia Learner']);
  expect(peopleReads.at(-1)!.get('filter'), 'the directory read asks the kernel for linked people').toBe(JSON.stringify({ and: [{ field: 'actor_id', op: 'is_not_empty' }] }));
  await options.filter({ hasText: 'Gia Learner' }).getByRole('button').click();
  await expect(picker).toHaveValue('Gia Learner');
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => posts.length).toBe(1);
  expect(posts[0].person_id, 'the people picker sends the person\'s actor_id, not the directory id').toBe('00000000-0000-4000-8000-0000000bc002');
});
