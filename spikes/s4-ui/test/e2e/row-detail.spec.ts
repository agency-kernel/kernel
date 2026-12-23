// G-UIK-2: a list row's details open in place under the row: a toggle in the first cell (aria-expanded, aria-controls,
// named for its row), key-value cards with an icon tile and a title, the list's own fields only (no extra request).
// Checked at 375, 768 and 1440 px: no sideways scroll on the page. The learners page is compiled with a row_detail;
// the records API is mocked and every request is counted.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'middle', mode: 'remote', status: 'active', email: 'ana.martin@example.test', birth_date: '2011-04-09', created_at: '2026-09-01' },
  { id: 'l2', last_name: 'Bernard', first_name: 'Leo', level: 'high', mode: 'in_person', status: 'active', email: 'leo@example.test' },
];

async function setUp(page: Page, reads: string[], first: unknown = { field: 'last_name' }) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = (n: any): any => (Array.isArray(n) ? n.map(list).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(list).find(Boolean)) : undefined);
  const table = list(files.pages['page.learners']);
  delete table.props.collapse;
  delete table.props.card;
  table.props.columns = [first, { field: 'first_name' }, { field: 'status' }];
  table.props.row_detail = {
    label: 'Details',
    sections: [
      { label: 'Identity', icon: 'user', columns: 2, fields: ['first_name', 'last_name', 'level'] },
      { label: 'Contact', icon: 'mail', fields: ['email', 'mode'] },
    ],
  };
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
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records') reads.push(u.pathname);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: ROWS.length, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

for (const width of [375, 768, 1440] as const)
  test(`G-UIK-2 web: at ${width} px a row's details open under it and close again`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const reads: string[] = [];
    await setUp(page, reads);
    const row = page.locator('[data-node="list"] tbody tr[data-row="l1"]');
    await expect(row).toBeVisible();
    const toggle = row.getByRole('button', { name: 'Details: Martin' });
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(page.locator('[data-detail-of]')).toHaveCount(0);
    const before = reads.length;
    await toggle.focus();
    await page.keyboard.press('Enter');
    await expect(toggle, 'G-UIK-2: THE TOGGLE SAYS IT IS OPEN').toHaveAttribute('aria-expanded', 'true');
    const detail = page.locator('[data-detail-of="l1"]');
    await expect(detail, 'G-UIK-2: DETAILS UNDER THE ROW').toBeVisible();
    // right under its row, and pointed at by the toggle
    expect(await detail.evaluate((el) => el.previousElementSibling?.getAttribute('data-row')), 'G-UIK-2: DIRECTLY UNDER ITS ROW').toBe('l1');
    const region = page.locator(`#${await toggle.getAttribute('aria-controls')}`);
    await expect(region).toBeVisible();
    // key-value cards with an icon tile and a title, the list's own values
    const identity = detail.getByRole('region', { name: 'Identity', exact: true });
    await expect(identity.locator('.row-detail-icon svg'), 'G-UIK-2: AN ICON TILE PER CARD').toHaveCount(1);
    await expect(identity.locator('dt').first()).toBeVisible();
    await expect(detail.getByRole('region', { name: 'Contact', exact: true })).toContainText('ana.martin@example.test');
    // only the list query's own fields: a one-record field the server sent along (birth_date) is not shown
    await expect(detail, 'G-UIK-2: ONLY THE LIST QUERY\'S FIELDS').not.toContainText('2011');
    expect(reads.length, 'G-UIK-2: NO EXTRA REQUEST').toBe(before);
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-UIK-2: NO SIDEWAYS SCROLL').toBe(o.client);
    await page.keyboard.press('Enter');
    await expect(detail, 'G-UIK-2: CLOSES AGAIN').toHaveCount(0);
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  });

// The toggle is named for its row by the first cell's display text, also when that cell holds a pair (a date range).
test('G-UIK-2 web: a toggle over a pair first column reads the cell text, not [object Object]', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, [], { field: 'created_at', format: 'date_range', range: { to: 'created_at' } });
  const toggle = page.locator('[data-node="list"] tbody tr[data-row="l1"]').getByRole('button', { name: /^Details: / });
  await expect(toggle).toBeVisible();
  const name = (await toggle.getAttribute('aria-label')) ?? '';
  expect(name, 'G-UIK-2: THE TOGGLE NAMES ITS ROW IN WORDS').not.toContain('[object');
  expect(name).toMatch(/2026/);
});

// rev7 NIT (G-UIK-2): an empty first cell does not name the toggle "Details: —"; the row's id names it.
test('G-UIK-2 web: a row whose first cell is empty names its toggle by its id', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, [], { field: 'birth_date', format: 'date' });
  const row = page.locator('[data-node="list"] tbody tr[data-row="l2"]');
  await expect(row.getByRole('button', { name: /^Details: / })).toBeVisible();
  expect(await row.getByRole('button', { name: /^Details: / }).getAttribute('aria-label'), 'G-UIK-2: AN EMPTY FIRST CELL NAMES THE ROW BY ITS ID').toBe('Details: l2');
});
