// G-PCW-5: a table a bulk bar targets draws a selection column, web and native. The row boxes and the page box write
// the selected ids to page state (`selection:<table>`); the bar shows their count, sends them as one job and clears
// them after it. A table no bulk bar targets has no column. oakridge's learners page gets the bar in the compiled
// bundle; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = ['Adams', 'Brown', 'Clark'].map((last_name, i) => ({ id: `00000000-0000-4000-8000-00000000a00${i + 1}`, last_name, first_name: 'Sam', level: 'middle', status: 'active' }));
const BAR = { type: 'block', id: 'bar', block: 'bulk-bar@1', props: { targets: ['list'], actions: [{ command: 'learner.archive', label: 'Archive' }] } };

async function setUp(page: Page, withBar = true) {
  const files: any = structuredClone(loadTenant(TENANT));
  if (withBar) files.pages['page.learners'].layout.children.unshift(structuredClone(BAR));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const sent: unknown[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'bulk' && route.request().method() === 'POST') {
      const items = route.request().postDataJSON().items;
      sent.push(items);
      const results = items.map((x: any, i: number) => ({ item: i, id: x.id, outcome: 'ok' }));
      return json(route, 200, { id: 'job-1', entity, command: id, state: 'done', total: items.length, processed: items.length, results });
    }
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return sent;
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: rows picked in the table reach the bulk bar, go out as one job and are cleared after it`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const sent = await setUp(page);
    const errors = await open(page, base);
    const row = (n: string) => page.getByRole('checkbox', { name: `Select ${n}` });
    await expect(row('Adams')).toBeVisible();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await expect(bar, 'BULK SELECT: NO BAR BEFORE A ROW IS PICKED').toHaveCount(0);
    await row('Adams').click();
    await row('Clark').click();
    await expect(bar.getByText('2 selected'), 'BULK SELECT: THE BAR DOES NOT SEE THE PICKED ROWS').toBeVisible();
    const all = page.getByRole('checkbox', { name: 'Select the rows on this page' });
    await all.click();
    await expect(bar.getByText('3 selected')).toBeVisible();
    await all.click();
    await expect(bar).toHaveCount(0);
    await row('Brown').click();
    await bar.getByRole('button', { name: 'Archive' }).click();
    await expect.poll(() => sent).toEqual([[{ id: ROWS[1].id }]]);
    await expect(bar.getByText('1 succeeded, 0 refused')).toBeVisible();
    await expect(row('Brown'), 'BULK SELECT: THE SELECTION STAYS AFTER THE JOB').not.toBeChecked();
    expect(errors).toEqual([]);
  });
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  // rev8 #432 SHOULD 1: rows picked before a search may be out of sight after it; no action may reach them
  test(`${name}: a search clears the picked rows`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await setUp(page);
    const errors = await open(page, base);
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await page.getByRole('checkbox', { name: 'Select Adams' }).click();
    await expect(bar.getByText('1 selected')).toBeVisible();
    await page.getByRole('searchbox', { name: 'Search by name or email' }).fill('Brown');
    await expect(bar, 'BULK SELECT: PICKS OUTLIVE A SEARCH').toHaveCount(0);
    await expect(page.getByRole('checkbox', { name: 'Select Adams' })).not.toBeChecked();
    expect(errors).toEqual([]);
  });

  // rev8 #432 SHOULD 2 and NIT 3: cards pick rows too, each box in a touch-size hit area
  test(`${name}: rows picked on cards reach the bulk bar`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const sent = await setUp(page);
    const errors = await open(page, base);
    await expect(page.getByRole('table'), 'a phone draws cards').toHaveCount(0);
    const box = page.getByRole('checkbox', { name: 'Select Clark' });
    await box.click();
    const bar = page.getByRole('region', { name: 'Selected rows' });
    await expect(bar.getByText('1 selected'), 'BULK SELECT: A CARD BOX DOES NOT PICK').toBeVisible();
    const hit = name === 'web' ? page.locator('label.select-hit').filter({ has: box }) : box;
    const r = await hit.boundingBox();
    expect(Math.min(r!.width, r!.height), 'BULK SELECT: A CARD BOX UNDER THE TOUCH SIZE').toBeGreaterThanOrEqual(44);
    await bar.getByRole('button', { name: 'Archive' }).click();
    await expect.poll(() => sent).toEqual([[{ id: ROWS[2].id }]]);
    expect(errors).toEqual([]);
  });
}

test('web: a table no bulk bar targets has no selection column', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, false);
  const errors = await open(page, WEB);
  await expect(page.locator('[data-row]').first()).toBeVisible();
  await expect(page.getByRole('checkbox', { name: /^Select / }), 'BULK SELECT: A COLUMN WITHOUT A BAR').toHaveCount(0);
  expect(errors).toEqual([]);
});
