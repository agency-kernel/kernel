// Table limits (block B2) in the browser: a records table with 24 columns renders, its wide content scrolls inside
// the block and never the page, and a `rank` column shows positions (#1, #2) on web and native. The overflow menu of
// row actions is wired into the table with the records-blocks change (from 6 Dec); its logic is unit-tested. Native
// tables read preloaded page data only (no live records list yet), so the native rank cell is covered by the unit
// test of the shared format (`formatValue(1, 'rank')`).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'a', last_name: 'Doe', first_name: 'Jo', level: 'middle', mode: 'remote', status: 'active', email: 'jo@example.test', rank: 1 },
  { id: 'b', last_name: 'Roe', first_name: 'Sam', level: 'primary', mode: 'remote', status: 'active', email: 'sam@example.test', rank: 2 },
];

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      const base = ['last_name', 'first_name', 'level', 'mode', 'status', 'email'];
      n.props.columns = [{ field: 'rank', format: 'rank' }, ...Array.from({ length: 23 }, (_, i) => base[i % base.length])];
      n.props.collapse = undefined;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  files.tenant.queries['q.learners.list'].fields.push('rank');
  const { bundle, errors } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, entity === 'learner' ? { ...m, fields: [...m.fields, { name: 'rank', type: 'int', nullable: true, required: false, label: 'Rank', rules: {}, options: [] }] } : m);
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { errors };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

test('web: 24 columns render inside the block; a rank column shows #1, #2', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const s = await setUp(page);
  expect(s.errors.filter((e) => e.code !== 'ui.query.unknown_field')).toEqual([]);
  const errors = await open(page, WEB);
  const table = page.locator('[data-node="list"] table');
  await expect(page.locator('[data-node="list"]')).toHaveAttribute('data-columns', /^rank(,[a-z_]+){23}$/, { timeout: 10_000 });
  await expect(table.locator('thead th')).toHaveCount(25); // the 24 columns and the row actions'
  await expect(table.locator('tbody tr').first().locator('td').first()).toHaveText('#1');
  await expect(table.locator('tbody tr').nth(1).locator('td').first()).toHaveText('#2');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(errors).toEqual([]);
});
