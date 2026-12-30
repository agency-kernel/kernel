// k-list-refresh: a block header's refresh action reads the named blocks again. A learner added elsewhere (here: the
// mocked records API answers with one more row) shows after one press, with the filter the reader set kept (the next
// read sends it, the bar still holds it), and only the named list is read again. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const row = (i: number, last_name: string) => ({ id: `l${i}`, last_name, first_name: 'Ana', level: 'middle', mode: 'remote', status: 'active' });
const ROWS = [row(1, 'Martin'), row(2, 'Moreau')];
const ADDED = row(3, 'Martel');
const HEAD = {
  type: 'block',
  id: 'learners_head',
  block: 'widget-card@1',
  props: { variant: 'section', title: 'Learners' },
  actions: [{ refresh: ['list'], label: 'Read the learners again', icon: 'refresh' }],
};
// the reader's filter: a panel's level chips over the list
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', presentation: 'inline', fields: [{ field: 'level', kind: 'chips' }] } };
const LEVEL = { field: 'level', op: 'in', values: ['middle'] };

async function setUp(page: Page, base = WEB) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(HEAD, PANEL);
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
  const api = { added: false, lists: [] as URLSearchParams[], others: 0 };
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      // the kernel's operator table, which the panel's chips need
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && entity === 'learner' && !id) {
      api.lists.push(u.searchParams);
      const items = api.added ? [...ROWS, ADDED] : ROWS;
      return json(route, 200, { items, total: items.length, can: {} });
    }
    api.others++;
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return api;
}

test('k-list-refresh: ONE PRESS SHOWS A ROW ADDED ELSEWHERE, THE FILTER KEPT, ONLY THE NAMED LIST READ AGAIN', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const api = await setUp(page);
  const list = page.locator('[data-node="list"]');
  await expect(list.getByText('Moreau')).toBeVisible();
  // the reader filters the list: level middle
  const panel = page.getByRole('region', { name: 'Find learners' });
  const chip = panel.getByRole('button', { name: 'middle' });
  await chip.click();
  const filtered = () => JSON.parse(api.lists.at(-1)?.get('filter') || 'null');
  await expect.poll(filtered).toEqual(LEVEL);
  const bar = page.locator('[data-node="filters"]');
  await expect(bar).toHaveAttribute('data-filter', JSON.stringify(LEVEL));
  // a learner is added elsewhere: nothing on the page knows it yet
  api.added = true;
  await page.waitForTimeout(300);
  await expect(list.getByText('Martel')).toHaveCount(0);
  const reads = api.lists.length;
  const others = api.others;
  // the header's icon button, named for a screen reader
  const btn = page.locator('[data-node="learners_head"]').getByRole('button', { name: 'Read the learners again' });
  await expect(btn).toHaveAttribute('title', 'Read the learners again');
  await btn.click();
  await expect(list.getByText('Martel'), 'k-list-refresh: THE ROW ADDED ELSEWHERE SHOWS AFTER ONE PRESS').toBeVisible();
  expect(api.lists.length - reads, 'k-list-refresh: ONE READ OF THE LIST').toBe(1);
  expect(filtered(), 'k-list-refresh: THE READ KEEPS THE FILTER').toEqual(LEVEL);
  await expect(chip, 'k-list-refresh: THE PANEL STILL HOLDS THE FILTER').toHaveAttribute('aria-pressed', 'true');
  await expect(bar, 'k-list-refresh: THE BAR STILL HOLDS IT TOO').toHaveAttribute('data-filter', JSON.stringify(LEVEL));
  expect(api.others - others, 'k-list-refresh: NO OTHER BLOCK READ AGAIN').toBe(0);
  expect(errors).toEqual([]);
});

// pre-review F2: the native renderer reads the named list again too (its records blocks read through their own hook)
test('k-list-refresh native: ONE PRESS SHOWS A ROW ADDED ELSEWHERE, ONE READ OF THE LIST', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const api = await setUp(page, NATIVE);
  await expect(page.getByText('Moreau').first()).toBeVisible();
  api.added = true;
  await page.waitForTimeout(300);
  const reads = api.lists.length;
  await page.getByRole('button', { name: 'Read the learners again' }).first().click();
  await expect(page.getByText('Martel').first(), 'k-list-refresh native: THE ROW ADDED ELSEWHERE SHOWS AFTER ONE PRESS').toBeVisible();
  expect(api.lists.length - reads, 'k-list-refresh native: ONE READ OF THE LIST').toBe(1);
  expect(errors).toEqual([]);
});
