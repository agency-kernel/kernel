// k-form-show-if: a records form evaluates each field's `show_if` over its values (`form`): a field whose rule does not
// hold is not drawn, and a create does not send it (a value typed before it was hidden stays out of the write). The
// form is the records one (the API's metadata and writes), not the mock form.
import { test, expect, type Locator, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** Chooses an option of a field: a select on the web, the option itself in the native picker. */
async function pick(form: Locator, label: string, value: string) {
  const field = form.getByLabel(label, { exact: true });
  if ((await field.evaluate((e) => e.tagName)) === 'SELECT') return field.selectOption(value);
  await form.getByRole('radio', { name: value }).or(form.getByRole('button', { name: value })).first().click();
}

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  // the notes are asked only of a remote learner (a presentation rule over the form's values)
  const form = (n: any): any => (Array.isArray(n) ? n.map(form).find(Boolean) : n && typeof n === 'object' ? (n.id === 'new_form' ? n : Object.values(n).map(form).find(Boolean)) : undefined);
  const f = form(files.pages['page.learners']);
  for (const g of f.props.layout) g.fields = g.fields.map((x: any) => (typeof x === 'object' && x.field === 'notes' ? { ...x, show_if: "form.mode == 'remote'" } : x));
  const { bundle } = buildBundle(core, files);
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  // every client's documents (the web's and the native one's), compiled with the rule
  await page.route(`**/docs/${TENANT}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const client = core.clients.find((c) => c.id === parts[parts.indexOf(TENANT) + 1])!;
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'block' && n.id === 'new_form') n.props = { ...n.props, values: { site_id: 'params.site' } };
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

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: a field whose show_if does not hold is not drawn, and a create does not send it`, async ({ page }) => {
    const { posts } = await setUp(page);
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=${name === 'web' ? 'web-1' : 'native-1.4'}&locale=en#/page.learners?new=1&site=s7`);
    const form = page.locator('[data-node="new_form"], [data-testid="node-new_form"]').first();
    await form.getByLabel('First name').fill('Ada');
    await form.getByLabel('Last name').fill('Example');
    const notes = form.getByRole('textbox', { name: 'Notes', exact: true });
    // in person (the default): no notes asked
    await expect(form.getByLabel('Mode')).toBeVisible();
    await expect(notes, `k-form-show-if on ${name}: a field whose show_if does not hold is drawn`).toHaveCount(0);
    await pick(form, 'Mode', 'remote');
    await expect(notes).toBeVisible();
    await notes.fill('Bring a headset');
    // back to in person: the notes go, and the typed text is not sent
    await pick(form, 'Mode', 'in_person');
    await expect(notes).toHaveCount(0);
    await form.getByRole('button', { name: /save|create/i }).click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    const saved = posts.find((x) => !x.dry)!.body;
    expect(saved.mode).toBe('in_person');
    expect('notes' in saved, 'k-form-show-if: a create sent a hidden field').toBe(false);
  });

  test(`${name}: a field whose show_if holds is drawn and sent`, async ({ page }) => {
    const { posts } = await setUp(page);
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=${name === 'web' ? 'web-1' : 'native-1.4'}&locale=en#/page.learners?new=1&site=s7`);
    const form = page.locator('[data-node="new_form"], [data-testid="node-new_form"]').first();
    await form.getByLabel('First name').fill('Ada');
    await form.getByLabel('Last name').fill('Example');
    await pick(form, 'Mode', 'remote');
    await form.getByRole('textbox', { name: 'Notes', exact: true }).fill('Bring a headset');
    await form.getByRole('button', { name: /save|create/i }).click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    const saved = posts.find((x) => !x.dry)!.body;
    expect([saved.mode, saved.notes]).toEqual(['remote', 'Bring a headset']);
  });
}
