// G-PCW-24: a table's own filter on a field with no fixed choices draws a text box (a text) or yes/no (a yes/no
// field), web and native, and sends what the reader picks as the list's `f.<field>`. oakridge's learners list gets a
// text field and a yes/no field (contract and metadata, with the kernel's operators); the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [{ id: '00000000-0000-4000-8000-00000000b001', last_name: 'Adams', first_name: 'Sam', level: 'middle', status: 'active' }];
const ADDED = { city: { type: 'text', ops: ['eq', 'in', 'not_in', 'starts_with'], label: 'Town' }, subsidised: { type: 'bool', ops: ['eq'], label: 'Subsidised' } };

async function setUp(page: Page) {
  const c = structuredClone(core);
  const l = c.records.learner;
  for (const [name, f] of Object.entries(ADDED)) {
    l.fields[name] = { options: [], type: f.type, nullable: true, ref: null, scale: null };
    l.operators[name] = f.ops;
    l.list.filter.push(name);
  }
  const files: any = structuredClone(loadTenant(TENANT));
  const table = files.pages['page.learners'].layout.children.find((n: any) => n.block === 'table@2');
  table.props.filters = [{ field: 'city' }, { field: 'subsidised' }];
  const { bundle, errors } = buildBundle(c, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((x) => x.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: URLSearchParams[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta' && entity === 'learner') {
      const m: any = meta(entity);
      for (const [name, f] of Object.entries(ADDED)) m.fields.push({ name, type: f.type, nullable: true, required: false, label: f.label, rules: {}, ref: null, label_column: null, options: [] });
      m.list.filter.push(...Object.keys(ADDED));
      m.list.operators = { ...l.operators };
      return json(route, 200, m);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && entity === 'learner' && !id) {
      asked.push(u.searchParams);
      return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return asked;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: a table filter with no fixed choices draws a text box or yes/no and sends the pick`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const asked = await setUp(page);
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await expect(page.getByText('Adams').first()).toBeVisible();
    const town = page.getByRole(name === 'web' ? 'searchbox' : 'textbox', { name: 'Town' });
    await expect(town, 'TABLE FILTER E2E: no text box for a text field').toBeVisible();
    await town.fill('Lyon');
    await town.press('Enter');
    await expect.poll(() => asked.at(-1)?.get('f.city'), { message: 'TABLE FILTER E2E: the typed town is not sent' }).toBe('Lyon');
    if (name === 'web') await page.getByRole('combobox', { name: 'Subsidised' }).selectOption({ label: 'Yes' });
    else await page.getByRole('radiogroup', { name: 'Subsidised' }).getByRole('radio', { name: 'Yes' }).click();
    await expect.poll(() => asked.at(-1)?.get('f.subsidised'), { message: 'TABLE FILTER E2E: yes/no is not sent' }).toBe('true');
    expect(errors).toEqual([]);
  });
}
