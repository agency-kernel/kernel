// G64: tabs as filter presets over one table, on oakridge's sessions list wrapped in a strip of kind tabs
// (test/tab-presets.ts), documents compiled here and served with page.route, the records API mocked. Switching a tab
// changes the filter of the same list request (one request, never one per tab) and keeps the address's state.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { addKindTabs } from '../tab-presets';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const occ = (id: string, kind: string) => ({ id, title: `Session ${id}`, starts_at: '2026-12-01T16:00:00Z', ends_at: '2026-12-01T17:00:00Z', status: 'planned', delivery_mode: 'in_person', kind, time_zone: 'Europe/London', version: 1, _can: {} });
const ROWS = [occ('o1', 'tutorial'), occ('o2', 'meeting')];

async function setUp(page: Page) {
  const files: any = addKindTabs(structuredClone(loadTenant(TENANT)));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries }));
  /** The filter of each sessions list request, in order (null: none). */
  const lists: (unknown | null)[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    // the bar offers the operators the list contract serves (the shared mock leaves them out)
    if (kind === 'meta' && blueprints[entity]) {
      const m: any = meta(entity);
      m.list = { ...m.list, operators: (core as any).records?.[entity]?.operators ?? {} };
      return json(route, 200, m);
    }
    if (kind === 'meta') return json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'occurrence' && !id) {
      const f = u.searchParams.get('filter');
      lists.push(f ? JSON.parse(f) : null);
      const kinds = f ? JSON.stringify(f) : '';
      const rows = ROWS.filter((r) => !kinds || kinds.includes(r.kind));
      return json(route, 200, { items: rows, total: rows.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { lists };
}
const open = (page: Page, hash: string) => page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en${hash}`);
const MEETINGS = { field: 'kind', op: 'eq', value: 'meeting' };

test('G64: a preset tab filters the same list request, one request, its choice kept in the address', async ({ page }) => {
  const { lists } = await setUp(page);
  await open(page, '#/page.sessions?keep=1');
  const strip = page.locator('[data-presets="kinds"]');
  await expect(strip.getByRole('tab', { name: 'All' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[data-row="o2"]')).toHaveCount(1);
  expect(lists.at(-1), 'G64: the all tab adds no filter').toBeNull();
  const before = lists.length;
  await strip.getByRole('tab', { name: 'Meetings' }).click();
  await expect(page).toHaveURL(/kinds=meetings/);
  // the address keeps what it held
  await expect(page).toHaveURL(/keep=1/);
  await expect(strip.getByRole('tab', { name: 'Meetings' })).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[data-row="o1"]')).toHaveCount(0);
  await expect.poll(() => lists.at(-1), { message: 'G64: the preset is the filter of the list request' }).toEqual(MEETINGS);
  // one list request for the tab, not one per tab
  await page.waitForTimeout(300);
  expect(lists.length - before).toBe(1);
  // a reload keeps the preset (it is in the address)
  await page.reload();
  await expect(strip.getByRole('tab', { name: 'Meetings' })).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => lists.at(-1)).toEqual(MEETINGS);
});

test('G64: the preset is ANDed with the filter bar, never in its place', async ({ page }) => {
  const { lists } = await setUp(page);
  await open(page, '#/page.sessions?kinds=meetings');
  await expect.poll(() => lists.at(-1)).toEqual(MEETINGS);
  const bar = page.getByRole('form', { name: 'Filters' });
  await bar.getByRole('group', { name: 'Status' }).getByLabel('Status: Filters').selectOption('in');
  await bar.getByRole('group', { name: 'Status' }).getByRole('checkbox').first().check();
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect
    .poll(() => lists.at(-1), { message: 'G64: the preset and the bar both hold' })
    .toEqual({ and: [MEETINGS, expect.objectContaining({ field: 'status' })] });
});
