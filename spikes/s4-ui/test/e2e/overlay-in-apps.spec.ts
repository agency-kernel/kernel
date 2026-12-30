// k-overlay-in-apps (ADR 030 decision 11): the agency's published screen changes reach the web app. The learners page
// is compiled as usual; the records API is mocked, its /v1/screens/learner/live answering the live changes: a hidden
// node, a hidden column, a column order, a menu item's text and a hidden menu item. Checked at 375 and 1440 px. With
// no live changes (the read fails) the page shows as compiled.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [{ id: 'l1', first_name: 'Ana', last_name: 'Martin', level: 'middle', mode: 'remote', status: 'active', created_at: '2026-09-01' }];
const LIVE = {
  version: 4,
  nodes: [
    { page: 'page.learners', node: 'kpis', hidden: true },
    { page: 'page.learners', node: 'list', hide_fields: ['mode'], field_order: ['first_name'] },
  ],
  labels: {},
  menu: { hidden: ['page.cohorts'], order: ['page.settings'] },
};

async function setUp(page: Page, live: unknown, base = WEB, start = 'page.learners', only?: string, edit: (files: any) => void = () => {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  edit(files);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') {
      asked.push(u.pathname + u.search);
      // a real server answers an entity the caller cannot view as unknown (422); `only` plays that
      if (only && entity !== only) return json(route, 422, { code: 'entity.unknown', params: { entity } });
      return live ? json(route, 200, live) : json(route, 503, { code: 'internal.error' });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: 1, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${start}`);
  return asked;
}

const headers = (page: Page) => page.locator('[data-node="list"] thead th').allInnerTexts();

for (const width of [375, 1440] as const)
  test(`overlay-in-apps web: at ${width} px the published changes show (hidden node and column, order, menu)`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const asked = await setUp(page, LIVE);
    const list = page.locator('[data-node="list"]');
    await expect(list).toBeVisible();
    await expect(page.locator('[data-node="kpi_active"]'), 'OVERLAY: A HIDDEN NODE IS NOT SHOWN').toHaveCount(0);
    if (width === 1440) {
      await expect(list.locator('thead th').first()).toBeVisible(); // the list is there before its columns
      const h = (await headers(page)).map((t) => t.trim()).filter(Boolean);
      expect(h.join('|'), 'OVERLAY: A HIDDEN COLUMN IS NOT SHOWN').not.toMatch(/Mode/i);
      expect(h[0], 'OVERLAY: THE COLUMN ORDER HOLDS').toMatch(/First name/i);
      await expect(page.getByRole('link', { name: /^Settings$/ }).first()).toBeVisible();
      const menu = await page.getByRole('link', { name: /^(Settings|Reports|Learners)$/ }).allInnerTexts();
      expect(menu[0], 'OVERLAY: THE MENU ORDER').toBe('Settings');
    }
    await expect(page.getByRole('link', { name: /^Cohorts$/ }), 'OVERLAY: A HIDDEN MENU ITEM').toHaveCount(0);
    expect(asked.some((a) => a.startsWith('/v1/screens/learner/live')), 'the app reads the live changes of the page\'s entity').toBe(true);
  });

test('overlay-in-apps web: when the live changes cannot be read the page shows as compiled', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, null);
  await expect(page.locator('[data-node="list"]')).toBeVisible();
  await expect(page.locator('[data-node="kpi_active"]'), 'OVERLAY: A FAILED READ SHOWS THE COMPILED PAGE').toHaveCount(1);
  await expect.poll(async () => (await headers(page)).join('|')).toMatch(/Mode/i); // the list is there before its columns
});

test('overlay-in-apps native: the same changes apply in the native renderer', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const asked = await setUp(page, LIVE, NATIVE);
  await expect(page.getByText('Martin').first()).toBeVisible();
  expect(asked.some((a) => a.startsWith('/v1/screens/learner/live')), 'OVERLAY: NATIVE READS THE LIVE CHANGES').toBe(true);
  await expect(page.locator('[data-node="kpi_active"], [data-testid="kpi_active"]'), 'OVERLAY: NATIVE HIDES THE NODE').toHaveCount(0);
});

// rev7 #43 MUST 1: the menu is the principal's, so a page that reads no records shows it too. The server answers only
// `learner` here (any other entity is unknown, 422), as for a caller who may view that one entity.
for (const width of [375, 1440] as const)
  test(`overlay-in-apps web: at ${width} px a page that reads no records shows the published menu`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const asked = await setUp(page, LIVE, WEB, 'page.sessions', 'learner');
    await expect(page.getByText(/^Settings$/).first()).toBeVisible();
    await expect.poll(async () => (await page.getByText(/^(Settings|Reports|Learners)$/).allInnerTexts())[0], { message: 'OVERLAY: THE MENU ORDER ON A PAGE WITHOUT RECORDS' }).toBe('Settings');
    await expect(page.getByText(/^Cohorts$/), 'OVERLAY: THE HIDDEN MENU ITEM ON A PAGE WITHOUT RECORDS').toHaveCount(0);
    expect(asked.some((a) => a.startsWith('/v1/screens/learner/live')), 'OVERLAY: THE MENU IS READ ON EVERY PAGE').toBe(true);
  });

// G-PCL-17 (1): the bell's query (entity inbox) is a source of its own, not a blueprint: the app never asks for its
// live changes (the server refuses them, a console error on every page with the bell). Its blueprint entities are
// still read.
test('overlay-in-apps web: a page with an inbox query asks no live changes for it, and reads its blueprint entities', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const errors: string[] = [];
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  // the learners page with the member's inbox on it (the bell's query, entity inbox)
  const asked = await setUp(page, LIVE, WEB, 'page.learners', undefined, (files) =>
    files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'inbox', block: 'inbox@1', props: { query: 'q.inbox', max: 5 } }),
  );
  await expect(page.locator('[data-node="list"]')).toBeVisible();
  await expect(page.locator('[data-node="kpi_active"]'), 'the live changes are applied').toHaveCount(0);
  expect(asked.some((a) => a.startsWith('/v1/screens/learner/live')), 'the page\'s blueprint entity is read').toBe(true);
  expect(asked.filter((a) => /\/v1\/screens\/(inbox|settings)\//.test(a)), 'OVERLAY: NO LIVE READ FOR AN INBOX SOURCE').toEqual([]);
  expect(errors).toEqual([]);
});

// G-PCL-17 (2): crossing a width step reads the page's document for the new size; while its live changes are read the
// page keeps the one it shows, so a half-filled form keeps its text (it was unmounted and wiped).
for (const [from, to, size] of [[1680, 1280, 'large'], [390, 844, 'expanded']] as const)
  test(`overlay-in-apps web: a half-filled form keeps its text when the width crosses a step (${from} to ${to} px)`, async ({ page }) => {
    await page.setViewportSize({ width: from, height: 900 });
    await setUp(page, LIVE, WEB, 'page.learners?new=1');
    const first = () => page.locator('[data-node="new_form"]').getByLabel(/First name/i);
    await expect(first()).toBeVisible();
    await first().fill('Noor');
    await page.setViewportSize({ width: to, height: 900 });
    // the document of the new size is shown (its live changes applied) before the form is checked
    await expect(page.locator('.app')).toHaveAttribute('data-size', size);
    await expect(first()).toBeVisible();
    await expect(first(), 'OVERLAY: A HALF-FILLED FORM KEEPS ITS TEXT ACROSS A WIDTH STEP').toHaveValue('Noor');
  });
