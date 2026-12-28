// One form with variants (ADR 033 decision 13): two roles open the same create form and each is asked the fields meant
// for them, on the web and on the native client; what is sent holds nothing of the other variant.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, role: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  const coordinator = files.cedar.roles.coordinator;
  coordinator.commands = [...coordinator.commands, 'learner.create'];
  coordinator.queries = [...new Set([...coordinator.queries, ...files.cedar.roles.manager.queries])];
  const form = (n: any): any => (Array.isArray(n) ? n.map(form).find(Boolean) : n && typeof n === 'object' ? (n.id === 'new_form' ? n : Object.values(n).map(form).find(Boolean)) : undefined);
  const layout = form(files.pages['page.learners']).props.layout;
  // the site comes from the route; the notes are the manager's, the birth date the coordinator's
  form(files.pages['page.learners']).props.values = { site_id: 'params.site' };
  layout[0].fields = layout[0].fields.map((f: any) => (f === 'birth_date' ? { field: f, applies_when: { audience: 'coordinator' } } : f));
  layout[2].applies_when = { audience: 'manager' };
  files.pages['page.learners'].params = { ...files.pages['page.learners'].params, site: { type: 'string' } };
  const { bundle } = buildBundle(core, files);
  await page.route(`**/docs/${TENANT}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const client = core.clients.find((c) => c.id === parts[parts.indexOf(TENANT) + 1])!;
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries }));
  const posts: any[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      if (u.searchParams.get('dry_run') === 'true') return json(route, 200, { record: { id: 'p9', ...body } });
      posts.push(body);
      return json(route, 201, { id: 'p9', ...body });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return posts;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const [role, asked, absent] of [['manager', 'Notes', 'Birth date'], ['coordinator', 'Birth date', 'Notes']] as const)
    test(`${name}: a ${role} gets their variant of the form`, async ({ page }) => {
      const posts = await setUp(page, role);
      await page.goto(`${base}/?tenant=${TENANT}&roles=${role}&client=${name === 'web' ? 'web-1' : 'native-1.4'}&locale=en#/page.learners?new=1&site=s7`);
      const form = page.locator('[data-node="new_form"], [data-testid="node-new_form"]').first();
      await form.getByLabel('First name').fill('Ada');
      await form.getByLabel('Last name').fill('Example');
      await expect(form.getByLabel(asked, { exact: true }).first()).toBeVisible();
      await expect(form.getByLabel(absent, { exact: true }), `FORM VARIANT SCREEN on ${name}: a ${role} is asked a field of the other variant`).toHaveCount(0);
      await form.getByRole('button', { name: /save|create/i }).click();
      await expect.poll(() => posts.length).toBe(1);
      expect(absent === 'Notes' ? 'notes' in posts[0] : 'birth_date' in posts[0]).toBe(false);
    });
