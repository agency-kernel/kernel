// G36: a records table declared `collapse: cards` shows its rows as cards on a phone (the compact size class), the card
// title from `card` or the first column, and stays a table on a wide screen and without the prop. Documents are
// compiled here and served with page.route; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'b1', status: 'active' },
  { id: 'l2', last_name: 'Bernard', first_name: 'Leo', level: 'a2', status: 'active' },
];

async function setUp(page: Page, props: Record<string, unknown> | null) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = (n: any): any => (Array.isArray(n) ? n.map(list).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(list).find(Boolean)) : undefined);
  const table = list(files.pages['page.learners']);
  delete table.props.collapse;
  delete table.props.card;
  if (props) Object.assign(table.props, props);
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
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: ROWS.length, by: {} });
    if (kind === 'records' && entity === 'learner') return json(route, 200, { items: ROWS, total: ROWS.length, can: { create: true } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
}

const open = (page: Page) => page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);

test('on a phone, a list declared collapse: cards shows cards titled by the first column', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, { collapse: 'cards' });
  await open(page);
  const list = page.locator('[data-node="list"]');
  await expect(list.locator('li.card'), 'one card per row on a phone').toHaveCount(2);
  await expect(list.locator('li.card .card-title').first(), 'the card title is the first column').toHaveText('Martin');
  await expect(list.locator('table.tbl'), 'no table on a phone').toHaveCount(0);
});

test("on a phone, the card's own title field wins over the first column", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, { collapse: 'cards', card: { title: 'first_name', meta: ['level'] } });
  await open(page);
  await expect(page.locator('[data-node="list"] li.card .card-title').first(), "the card's title field").toHaveText('Ana');
});

test('on a wide screen the same list stays a table', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, { collapse: 'cards' });
  await open(page);
  const list = page.locator('[data-node="list"]');
  await expect(list.locator('table.tbl tbody tr'), 'a table on a wide screen').toHaveCount(2);
  await expect(list.locator('li.card')).toHaveCount(0);
});

test('on a phone, a list without collapse: cards stays a table', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, null);
  await open(page);
  await expect(page.locator('[data-node="list"] table.tbl tbody tr'), 'no collapse, no cards').toHaveCount(2);
});
