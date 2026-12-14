// weekly-grid@1 (block B4) in the browser: the windows of the list drawn on a days x times grid; picking two empty
// cells of a day and Add creates one window through the create command (typed minutes, the bound fixed values),
// picking a window and Remove runs the row command; a refusal shows; a reader without the commands, or whom the
// server does not let write (list and row flags), gets a read-only grid. Native harness: the per-day list with the same writes. The page is added to oakridge (test/weekly-grid.ts);
// the records API is mocked and keeps the rows it is sent.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { addWeeklyPage, WEEKLY, WEEKLY_PAGE_ID } from '../weekly-grid';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const PARTY = '00000000-0000-4000-8000-0000000a0001';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, commands?: string[], refuse = false, serverLets = true) {
  const files: any = addWeeklyPage(structuredClone(loadTenant(TENANT)), ['manager'], commands);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const rows: any[] = [{ id: 'w1', party_id: PARTY, weekday: 'tue', start_minute: 540, end_minute: 630, status: 'active' }];
  const writes: { path: string; body: any }[] = [];
  const lists: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, cmd] = u.pathname.split('/').filter(Boolean);
    if (route.request().method() === 'POST') {
      const body = route.request().postDataJSON();
      writes.push({ path: u.pathname, body });
      if (refuse) return json(route, 422, { code: 'record.invalid', params: { field: 'start_minute' } });
      if (!id) rows.push({ id: `w${rows.length + 1}`, status: 'active', ...body });
      else if (cmd === 'archive') rows.splice(rows.findIndex((r) => r.id === id), 1);
      return json(route, 201, { id: 'x', version: 1 });
    }
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && entity === WEEKLY.entity && !id) {
      lists.push(u.search);
      // as the kernel answers: the list says whether the reader may create, each row which of its commands they may run
      return json(route, 200, { items: rows.map((r) => ({ ...r, _can: { edit: serverLets, archive: serverLets } })), total: rows.length, can: { create: serverLets } });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { writes, lists };
}

async function open(page: Page, base: string, party: string = PARTY) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${WEEKLY_PAGE_ID}?party=${party}&site=s1`);
  return errors;
}

test('web: windows on the grid; two cells and Add create one window; a window and Remove run the row command', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.getByRole('columnheader')).toHaveCount(5);
  await expect(grid.getByRole('rowheader')).toHaveCount(8); // 8:00 to 12:00 by 30 minutes
  // the list is read for the party of the page
  expect(api.lists.some((s) => new URLSearchParams(s).get('f.party_id') === PARTY)).toBe(true);
  // the existing window covers 09:00-10:30 on the second day
  await expect(grid.locator('td.wg-set')).toHaveCount(3);
  const cell = (day: string, hm: string) => grid.getByRole('button', { name: new RegExp(`^${day} ${hm}–`) });
  await expect(cell('tue', '09:30')).toHaveAccessibleName(/09:00–10:30$/);
  // add Monday 08:00-09:00 (two cells)
  await cell('mon', '08:00').click();
  await cell('mon', '08:30').click();
  const bar = grid.getByRole('group', { name: 'Selection' });
  await expect(bar).toContainText('08:00–09:00');
  await bar.getByRole('button', { name: 'Add' }).click();
  await expect.poll(() => api.writes.length).toBe(1);
  expect(api.writes[0].path).toBe('/v1/records/availability');
  expect(api.writes[0].body).toMatchObject({ party_id: PARTY, site_id: 's1', kind: 'available', weekday: 'mon', start_minute: 480, end_minute: 540 });
  expect(api.writes[0].body.valid_from).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  await expect(grid.locator('td.wg-set')).toHaveCount(5); // the page re-read
  // a selection overlapping a window cannot be added
  await cell('tue', '08:30').click();
  await cell('tue', '10:00').click(); // covered: selects the window instead
  await expect(bar.getByRole('button', { name: 'Remove' })).toBeVisible();
  await bar.getByRole('button', { name: 'Remove' }).click();
  await expect.poll(() => api.writes.map((w) => w.path)).toContain('/v1/records/availability/w1/archive');
  await expect(grid.locator('td.wg-set')).toHaveCount(2);
  expect(errors).toEqual([]);
});

test('web: an overlapping selection cannot be added; a refusal shows; no sideways page scroll at 360 px', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  const api = await setUp(page, undefined, true);
  const errors = await open(page, WEB);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  const cell = (day: string, hm: string) => grid.getByRole('button', { name: new RegExp(`^${day} ${hm}–`) });
  const bar = grid.getByRole('group', { name: 'Selection' });
  // 08:30 to 11:30 on the day of the 09:00-10:30 window
  await cell('tue', '08:30').click();
  await cell('tue', '11:00').click();
  await expect(bar).toContainText('08:30–11:30');
  await expect(bar.getByRole('status')).toHaveText('This overlaps a time already set.');
  await expect(bar.getByRole('button', { name: 'Add' })).toBeDisabled();
  // a refused write shows its reason and keeps the selection
  await cell('wed', '08:00').click();
  await bar.getByRole('button', { name: 'Add' }).click();
  await expect(grid.getByRole('alert')).toBeVisible();
  await expect(bar).toContainText('08:00–08:30');
  expect(api.writes).toHaveLength(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(errors).toEqual([]);
});

test('web: without the commands the grid is read-only', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, []);
  const errors = await open(page, WEB);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.locator('td.wg-set')).toHaveCount(3);
  await expect(grid.getByRole('button')).toHaveCount(0);
  await expect(grid.getByRole('img', { name: /^tue 09:00–09:30: 09:00–10:30$/ })).toHaveCount(1);
  expect(errors).toEqual([]);
});

test('web: the server does not let the reader write: read-only, though the commands are in the document', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, undefined, false, false);
  const errors = await open(page, WEB);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.locator('td.wg-set')).toHaveCount(3);
  await expect(grid.getByRole('img', { name: /^tue 09:00–09:30: 09:00–10:30$/ })).toHaveCount(1);
  await expect(grid.getByRole('button')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('G80: a person with no linked user yet: no list is read, nothing can be added, the grid says what to set first', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB, '');
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.getByRole('note')).toHaveText(/first/);
  await expect(grid.locator('table')).toHaveCount(0);
  await expect(grid.getByRole('button')).toHaveCount(0);
  await page.waitForLoadState('networkidle');
  // an empty party filter would list every window the reader sees: the grid reads nothing until it is bound
  expect(api.lists).toEqual([]);
  expect(api.writes).toEqual([]);
  expect(errors).toEqual([]);
});

test('native: windows per day; add and remove through the same commands', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, NATIVE);
  const grid = page.getByRole('region', { name: 'Weekly times' });
  await expect(grid.getByRole('group', { name: 'tue' }).getByRole('button', { name: /09:00–10:30/ })).toBeVisible();
  const add = grid.getByRole('group', { name: 'Add' });
  await add.getByRole('button', { name: 'thu' }).click();
  await add.getByLabel('From').fill('14:00');
  await add.getByLabel('To').fill('15:30');
  await add.getByRole('button', { name: 'Add' }).click();
  await expect.poll(() => api.writes[0]?.body).toMatchObject({ weekday: 'thu', start_minute: 840, end_minute: 930, party_id: PARTY });
  await grid.getByRole('button', { name: 'Remove tue 09:00–10:30' }).click();
  await expect.poll(() => api.writes.map((w) => w.path)).toContain('/v1/records/availability/w1/archive');
  expect(errors).toEqual([]);
});
