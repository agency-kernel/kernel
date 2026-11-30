// G26/G92: a create form given values from the route or the row (`values`): a field it lays out starts with its value
// and stays editable; any other is fixed, sent with every preview and write (a room under its school, a contact
// under its organisation). The `values` prop joins the form's schema after the schema split (F0-a): until then this
// test adds it to the compiled document, as the compiler will send it.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  // the create form lays out no site: the site comes from the route
  const form = (n: any): any => (Array.isArray(n) ? n.map(form).find(Boolean) : n && typeof n === 'object' ? (n.id === 'new_form' ? n : Object.values(n).map(form).find(Boolean)) : undefined);
  const f = form(files.pages['page.learners']);
  for (const g of f.props.layout) g.fields = g.fields.filter((x: any) => (typeof x === 'string' ? x : x.field) !== 'site_id');
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'block' && n.id === 'new_form') n.props = { ...n.props, values: { site_id: 'params.site', level: '"high"' } };
      Object.values(n).forEach(visit);
    };
    visit(doc.root);
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: { dry: boolean; body: any }[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      posts.push({ dry, body });
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'p9', ...body } } : { id: 'p9', ...body });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return { posts };
}

test('G26: a create form takes its parent from the route; a value it lays out starts filled and stays editable', async ({ page }) => {
  const { posts } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1&site=s7`);
  const form = page.locator('[data-node="new_form"]');
  // the given level, shown and editable; no site field on screen
  await expect(form.getByLabel('Level')).toHaveValue('high');
  await expect(form.locator('[data-ref], #new_form-site_id')).toHaveCount(0);
  await form.getByLabel('First name').fill('Ada');
  await form.getByLabel('Last name').fill('Example');
  await form.getByLabel('Level').selectOption('middle');
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
  const saved = posts.find((x) => !x.dry)!.body;
  expect([saved.site_id, saved.level, saved.first_name]).toEqual(['s7', 'middle', 'Ada']);
  // the previews carried the site too
  expect(posts.filter((x) => x.dry).every((x) => x.body.site_id === 's7')).toBe(true);
});
