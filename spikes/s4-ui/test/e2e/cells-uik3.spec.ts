// G-UIK-3: table cell formats. A letter avatar (initials on a category tone, the name as text), a status pill over a
// stage pill, an x/y counter pill (success once complete), a date-range bar. Checked at 375, 768 and 1440 px: no
// sideways scroll on the page. The avatar's initials are decoration; a screen reader reads the name. The learners page
// is compiled with these columns; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, noErrors, open, url, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'l1', full_name: 'Ana Martin', last_name: 'Martin', status: 'active', stage: 'late', done: 5, total: 5, starts_on: '2026-09-01', ends_on: '2027-07-05' },
  { id: 'l2', full_name: 'Leo Bernard', last_name: 'Bernard', status: 'archived', stage: 'on_time', done: 2, total: 5, starts_on: '2026-09-01', ends_on: '2027-07-05' },
];

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = (n: any): any => (Array.isArray(n) ? n.map(list).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(list).find(Boolean)) : undefined);
  const table = list(files.pages['page.learners']);
  delete table.props.card;
  delete table.props.collapse;
  table.props.columns = [
    { field: 'full_name', format: 'avatar' },
    { field: 'status', format: 'pill', tone_map: { active: 'success', archived: 'neutral' }, secondary: 'stage', secondary_as: { format: 'pill', tone_map: { late: 'danger', on_time: 'success' } } },
    { field: 'done', format: 'counter', range: { to: 'total' }, label: 'Sessions' },
    { field: 'starts_on', format: 'date_range', range: { to: 'ends_on' }, label: 'Period', priority: 5 },
  ];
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
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: ROWS.length, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

const row = (page: Page, id: string) => page.locator(`[data-node="list"] tbody tr[data-row="${id}"]`);

for (const width of [375, 768, 1440] as const)
  test(`G-UIK-3 web: at ${width} px avatars, stacked pills, counters and date bars draw in their cells`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page);
    const r1 = row(page, 'l1');
    await expect(r1).toBeVisible();
    // the avatar: initials on a category tone, hidden from screen readers; the name is the cell's text
    const avatar = r1.locator('.avatar');
    await expect(avatar, 'G-UIK-3: LETTER AVATAR').toHaveText('AM');
    await expect(avatar).toHaveAttribute('aria-hidden', 'true');
    await expect(avatar).toHaveAttribute('data-tone', /^category\.[1-8]$/);
    await expect(r1.getByRole('cell').first()).toHaveAccessibleName(/Ana Martin/);
    // two stacked pills: the status, and under it the stage in its own tone
    const pills = r1.getByRole('cell').nth(1).locator('.badge.pill');
    await expect(pills, 'G-UIK-3: STACKED PILLS').toHaveCount(2);
    await expect(pills.nth(1)).toHaveAttribute('data-tone', 'danger');
    const [a, b] = [(await pills.nth(0).boundingBox())!, (await pills.nth(1).boundingBox())!];
    expect(b.y, 'G-UIK-3: THE SECOND PILL UNDER THE FIRST').toBeGreaterThanOrEqual(a.y + a.height - 1);
    // the counter: 5/5 complete, 2/5 under way
    await expect(r1.locator('.counter'), 'G-UIK-3: COUNTER PILL').toHaveText('5/5');
    await expect(r1.locator('.counter')).toHaveAttribute('data-tone', 'success');
    await expect(row(page, 'l2').locator('.counter')).toHaveText('2/5');
    await expect(row(page, 'l2').locator('.counter')).toHaveAttribute('data-tone', 'info');
    // the date range: a bar between its two ends, named for a screen reader (unless the width hid the column)
    const note = page.locator('[data-hidden-columns]');
    const hidden = (await note.count()) ? ((await note.getAttribute('data-hidden-columns')) ?? '') : '';
    if (width === 1440) expect(hidden, 'the period shows on a wide screen').toBe('');
    if (!hidden.includes('starts_on')) await expect(r1.locator('.timeline'), 'G-UIK-3: DATE-RANGE BAR').toHaveAttribute('aria-label', /2026.*–.*2027/);
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-UIK-3: NO SIDEWAYS SCROLL').toBe(o.client);
  });

// The mock API path (the mock table's own cell) draws `secondary_as` too: one helper for both renderers.
test('G-UIK-3 web, mock API: a second line in its own format is a pill under the value', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.route('**/docs/**', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(find).find(Boolean));
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) t.props.columns = ['number', { field: 'payer', format: 'avatar' }, { field: 'status', format: 'pill', secondary: 'status', secondary_as: { format: 'pill', tone_map: { draft: 'warning' } } }];
    await route.fulfill({ response: res, json: doc });
  });
  noErrors(await open(page, url(WEB, { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' }, 'web-1'), false));
  const r = page.getByRole('row').filter({ hasText: 'BP-1042' }).first();
  const pills = r.getByRole('cell').nth(2).locator('.badge.pill');
  await expect(pills, 'G-UIK-3: MOCK STACKED PILLS').toHaveCount(2);
  await expect(pills.nth(1)).toHaveAttribute('data-tone', 'warning');
  await expect(r.locator('.avatar')).toHaveText('RP');
});
