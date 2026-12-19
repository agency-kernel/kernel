// G36: a records table declared `collapse: cards` shows its rows as cards on a phone (the compact size class), the card
// title from `card` or the first column, and stays a table on a wide screen and without the prop. Documents are
// compiled here and served with page.route; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'b1', status: 'active', birth_date: '2011-04-09', created_at: '2027-03-16T08:30:00Z' },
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

// G48: a card draws a date or a timestamp as the table would, never the raw ISO text: the column's format when a column
// shows the field, else a date as a date and a timestamp as a date and time.
const ISO = /\d{4}-\d{2}-\d{2}/;
for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G48 ${kind}: a card's date and timestamp fields are formatted, never raw`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 780 });
    await setUp(page, { collapse: 'cards', card: { title: 'first_name', meta: ['birth_date', 'created_at'] } });
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    const meta = kind === 'web' ? page.locator('[data-node="list"] li.card .meta').first() : page.getByText(/Apr/).first();
    // the date as the table's `date` format draws it (weekday, day, month), the timestamp with its year and time
    await expect(meta, `G48 ${kind}: the card meta shows the birth date`).toContainText('Apr 9');
    const text = (await meta.textContent()) ?? '';
    expect(text, `G48 ${kind}: no raw ISO date on a card (${text})`).not.toMatch(ISO);
    expect(text, `G48 ${kind}: the timestamp is drawn too (${text})`).toMatch(/2027/);
  });

// G-UX-5: a card's badge takes the format of the column showing the same field (here a numeric date), as the table
// cell does, and stays a pill; a badge field no column formats keeps the pill's text.
test('G-UX-5 web: a card badge takes its column\'s format', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, { collapse: 'cards', columns: ['last_name', { field: 'birth_date', format: 'date-numeric' }, 'status'], card: { title: 'first_name', badge: 'birth_date' } });
  await open(page);
  const badge = page.locator('[data-node="list"] li.card').first().locator('.pill');
  await expect(badge, 'G-UX-5: the badge in the column\'s numeric date format').toHaveText('04/09/2011');
});

// The native records door draws the same badge text (G-UX-5 on the phone, review round 4).
test('G-UX-5 native: a card badge takes its column\'s format', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, { collapse: 'cards', columns: ['last_name', { field: 'birth_date', format: 'date-numeric' }, 'status'], card: { title: 'first_name', badge: 'birth_date' } });
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  await expect(page.getByText('Ana').first()).toBeVisible();
  await expect(page.getByText('04/09/2011').first(), 'G-UX-5 native: the badge in the column\'s numeric date format').toBeVisible();
  await expect(page.getByText('2011-04-09')).toHaveCount(0);
});
