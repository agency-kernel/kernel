// order@1 (gap G98) in the browser: a list's rows in their display order; dragging a row's handle onto another row,
// or the arrow keys on a focused handle, moves the row, and only the rows whose order changes are written (each
// through the update command with its version); the new order is still there after a reload. A reader without the
// update command sees no handles. The row named by the page's `created` parameter is highlighted. Native harness: up
// and down buttons with the same writes. The page is added to oakridge (test/order.ts); the records API is mocked
// and keeps the order it is sent.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { addOrderPage, ORDER, ORDER_PAGE_ID } from '../order';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

type Opts = { rows?: { id: string; label: string; sort_order: number }[]; refuseWrite?: number; cap?: number };

async function setUp(page: Page, commands?: string[], refuse = false, opts: Opts = {}) {
  const files: any = addOrderPage(structuredClone(loadTenant(TENANT)), ['manager'], commands);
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
  const rows = opts.rows?.map((r) => ({ ...r, version: 1, status: 'active' })) ?? [
    { id: 'p1', label: 'Alpha', sort_order: 10, version: 1, status: 'active' },
    { id: 'p2', label: 'Bravo', sort_order: 20, version: 1, status: 'active' },
    { id: 'p3', label: 'Charlie', sort_order: 30, version: 1, status: 'active' },
    { id: 'p4', label: 'Delta', sort_order: 40, version: 1, status: 'active' },
  ];
  const writes: { method: string; path: string; body: any }[] = [];
  const lists: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (req.method() !== 'GET') {
      const body = req.postDataJSON();
      writes.push({ method: req.method(), path: u.pathname, body });
      if (refuse || writes.length === opts.refuseWrite) return json(route, 409, { code: 'record.stale', params: {} });
      const r = rows.find((x) => x.id === id)!;
      if (body.version !== r.version) return json(route, 409, { code: 'record.stale', params: {} });
      Object.assign(r, { sort_order: body.sort_order, version: r.version + 1 });
      return json(route, 200, { ...r, _can: { edit: true } });
    }
    if (kind === 'meta') return json(route, 200, meta(entity));
    if (kind === 'records' && entity === ORDER.entity && !id) {
      lists.push(u.search);
      // the list as the kernel answers it: sorted, at most `limit` rows (and at most `cap`, a lower tenant maximum)
      const limit = Math.min(Number(u.searchParams.get('limit') ?? 50), opts.cap ?? Infinity);
      const all = [...rows].sort((a, b) => a.sort_order - b.sort_order || a.id.localeCompare(b.id));
      const items = all.slice(0, limit).map((r) => ({ ...r, _can: { edit: true } }));
      return json(route, 200, { items, total: all.length, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { writes, rows, lists };
}

async function open(page: Page, base: string, extra = '') {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${ORDER_PAGE_ID}${extra}`);
  return errors;
}

const labels = (page: Page) => page.getByRole('region', { name: 'Programmes' }).locator('li .order-label').allTextContents();

test('web: dragging a row writes only that row; the order persists after a reload', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  // Delta onto Bravo: Delta takes second place, between 10 and 20
  await list.getByRole('button', { name: /^Reorder Delta:/ }).dragTo(list.locator('li[data-id="p2"]'));
  await expect.poll(() => api.writes.length).toBe(1);
  expect(api.writes[0]).toEqual({ method: 'PATCH', path: '/v1/records/programme/p4', body: { sort_order: 15, version: 1 } });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Delta', 'Bravo', 'Charlie']);
  await page.reload();
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Delta', 'Bravo', 'Charlie']);
  expect(api.writes).toHaveLength(1);
  expect(errors).toEqual([]);
});

test('web: the arrow keys on a focused handle move the row; the new position is announced', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  await list.getByRole('button', { name: /^Reorder Alpha:/ }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(list.getByRole('status')).toHaveText('Alpha: position 2 of 4');
  await expect.poll(() => api.writes.map((w) => [w.path, w.body.sort_order])).toEqual([['/v1/records/programme/p1', 25]]);
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Alpha', 'Charlie', 'Delta']);
  // the handle keeps the focus: End sends the row last (only it is written again)
  await expect(list.getByRole('button', { name: /^Reorder Alpha:/ })).toBeFocused();
  await page.keyboard.press('End');
  await expect.poll(() => api.writes.map((w) => [w.path, w.body])).toEqual([
    ['/v1/records/programme/p1', { sort_order: 25, version: 1 }],
    ['/v1/records/programme/p1', { sort_order: 50, version: 2 }],
  ]);
  await page.reload();
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Charlie', 'Delta', 'Alpha']);
  expect(errors).toEqual([]);
});

// rev6: the focus was given back on the next frame, which on a busy machine came before the handle was on again
test('web: the handle has the focus back once its move is saved, however slow the page; what was chosen since keeps it', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page);
  // the next frame comes at once, before anything is drawn
  await page.addInitScript(() => void (window.requestAnimationFrame = (f) => (f(0), 0)));
  await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  const handle = (n: string) => list.getByRole('button', { name: new RegExp(`^Reorder ${n}:`) });
  await handle('Alpha').focus();
  await page.keyboard.press('ArrowDown');
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Alpha', 'Charlie', 'Delta']);
  await expect(handle('Alpha'), 'THE MOVED ROW KEEPS THE FOCUS').toBeFocused();
  let save = () => {};
  const held = new Promise<void>((ok) => (save = ok));
  await page.route('**/v1/records/programme/*', async (route) => (await held, route.fallback()));
  await page.keyboard.press('ArrowDown');
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Charlie', 'Alpha', 'Delta']);
  const link = page.getByRole('link').first();
  await link.focus();
  save();
  await expect(handle('Alpha')).toBeEnabled();
  await expect(link, 'NO FOCUS IS TAKEN FROM WHAT WAS CHOSEN SINCE').toBeFocused();
});

test('web: a second move before the list is read again starts from what the first wrote', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  let read = () => {};
  const held = new Promise<void>((ok) => (read = ok));
  await page.route(/\/v1\/records\/programme\?/, async (route) => (await held, route.fallback()));
  const alpha = list.getByRole('button', { name: /^Reorder Alpha:/ });
  await alpha.focus();
  await page.keyboard.press('ArrowDown');
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Alpha', 'Charlie', 'Delta']);
  await expect(alpha).toBeFocused();
  await page.keyboard.press('End');
  await expect.poll(() => api.writes.map((w) => w.body), 'THE NEXT MOVE STARTS FROM WHAT WAS WRITTEN').toEqual([{ sort_order: 25, version: 1 }, { sort_order: 50, version: 2 }]);
  read();
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Charlie', 'Delta', 'Alpha']);
  await expect(list.getByRole('alert')).toHaveCount(0);
});

// rev8: the row moved last took the focus at any later new order, as long as the page was open
test('web: an order read later with another person\'s move in it leaves the focus where the person put it', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  let read = () => {};
  const held = new Promise<void>((ok) => (read = ok));
  await page.route(/\/v1\/records\/programme\?/, async (route) => (await held, route.fallback()));
  await list.getByRole('button', { name: /^Reorder Alpha:/ }).dragTo(list.locator('li[data-id="p2"]'));
  await expect.poll(() => api.writes.length).toBe(1);
  await expect(list.getByRole('button', { name: /^Reorder Alpha:/ })).toBeEnabled();
  await list.getByRole('heading').click();
  await expect(page.locator('body')).toBeFocused();
  // someone else sends Bravo last before the list is read again
  Object.assign(api.rows.find((r) => r.id === 'p2')!, { sort_order: 60, version: 2 });
  read();
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Charlie', 'Delta', 'Bravo']);
  await expect(page.locator('body'), 'AN ORDER READ LATER TAKES THE FOCUS').toBeFocused();
});

test('web: the read after the first move, answered while the second is being saved, does not put the list back', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page);
  await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  const gate = () => {
    let go = () => {};
    return { held: new Promise<void>((ok) => (go = ok)), go: () => go() };
  };
  const read = gate();
  const save = gate();
  await page.route(/\/v1\/records\/programme\?/, async (route) => (await read.held, route.fallback()));
  const alpha = list.getByRole('button', { name: /^Reorder Alpha:/ });
  await alpha.focus();
  await page.keyboard.press('ArrowDown');
  await expect.poll(() => labels(page)).toEqual(['Bravo', 'Alpha', 'Charlie', 'Delta']);
  await expect(alpha).toBeFocused();
  await page.route('**/v1/records/programme/*', async (route) => (await save.held, route.fallback()));
  await page.keyboard.press('End');
  const moved = ['Bravo', 'Charlie', 'Delta', 'Alpha'];
  await expect.poll(() => labels(page)).toEqual(moved);
  const answered = page.waitForResponse((r) => /\/v1\/records\/programme\?/.test(r.url()));
  read.go();
  await (await answered).finished();
  // long enough for the answer to be drawn, were it taken
  await page.waitForTimeout(300);
  expect(await labels(page), 'A READ FROM BEFORE THE MOVE BEING SAVED REPLACES IT').toEqual(moved);
  save.go();
  await expect(alpha).toBeEnabled();
  await expect.poll(() => labels(page)).toEqual(moved);
  await expect(list.getByRole('alert')).toHaveCount(0);
});

test('web: a refused write shows its reason and the list goes back to the stored order', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, undefined, true);
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  await list.getByRole('button', { name: /^Reorder Charlie:/ }).focus();
  await page.keyboard.press('ArrowUp');
  await expect(list.getByRole('alert')).toBeVisible();
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  expect(errors).toEqual([]);
});

test('web: a reader without the update command sees the order and no handles; the created row is highlighted', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page, []);
  const errors = await open(page, WEB, '?created=p3');
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie', 'Delta']);
  await expect(list.getByRole('button')).toHaveCount(0);
  await expect(list.locator('[draggable="true"]')).toHaveCount(0);
  await expect(list.locator('li.order-new')).toHaveAttribute('data-id', 'p3');
  await expect(list.locator('li.order-new')).toContainText('New');
  expect(api.writes).toHaveLength(0);
  expect(errors).toEqual([]);
});

test('native: up and down write the same single rows', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, NATIVE);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect(list.getByRole('button', { name: 'Up Delta' })).toBeVisible();
  await list.getByRole('button', { name: 'Up Delta' }).click();
  await expect.poll(() => api.writes.map((w) => [w.path, w.body.sort_order])).toEqual([['/v1/records/programme/p4', 25]]);
  await expect(list.getByRole('button', { name: 'Up Alpha' })).toBeDisabled();
  expect(errors).toEqual([]);
});

test('web: handles only when the block holds the whole list (REV-2 F1); it asks for the whole list in its order', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const many = Array.from({ length: 51 }, (_, i) => ({ id: `r${String(i).padStart(2, '0')}`, label: `Row ${i}`, sort_order: i }));
  const api = await setUp(page, undefined, false, { rows: many, cap: 50 });
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect(list.locator('li')).toHaveCount(50);
  // 50 of 51 siblings: no handles, nothing can be written
  await expect(list.getByRole('button')).toHaveCount(0);
  expect(api.writes).toHaveLength(0);
  const q = new URLSearchParams(api.lists[0]);
  expect([q.get('limit'), q.get('sort')]).toEqual(['200', 'sort_order']);
  expect(errors).toEqual([]);
});

test('web: a list one page would cut is read whole and reorders', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const many = Array.from({ length: 51 }, (_, i) => ({ id: `r${String(i).padStart(2, '0')}`, label: `Row ${i}`, sort_order: (i + 1) * 10 }));
  const api = await setUp(page, undefined, false, { rows: many });
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect(list.locator('li')).toHaveCount(51);
  await list.getByRole('button', { name: /^Reorder Row 50:/ }).focus();
  await page.keyboard.press('Home');
  // a free value above the first row: the one moved row is written, nothing else
  await expect.poll(() => api.writes.map((w) => w.path)).toEqual(['/v1/records/programme/r50']);
  expect(api.writes[0].body.sort_order).toBeLessThan(10);
  expect(errors).toEqual([]);
});

test('web: a refusal in the middle of a renumbering puts back the rows already written (REV-2 F2)', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  // 0, 1, 2: no free value above 0, so moving Charlie to the top renumbers c, a, b
  const rows = [
    { id: 'a', label: 'Alpha', sort_order: 0 },
    { id: 'b', label: 'Bravo', sort_order: 1 },
    { id: 'c', label: 'Charlie', sort_order: 2 },
  ];
  const api = await setUp(page, undefined, false, { rows, refuseWrite: 2 });
  const errors = await open(page, WEB);
  const list = page.getByRole('region', { name: 'Programmes' });
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie']);
  await list.getByRole('button', { name: /^Reorder Charlie:/ }).focus();
  await page.keyboard.press('Home');
  await expect(list.getByRole('alert')).toBeVisible();
  // the 2nd of 3 writes (a) is refused: b is never written and c is put back with the version its write returned
  await expect.poll(() => api.writes.map((w) => [w.path.split('/').pop(), w.body.sort_order, w.body.version])).toEqual([
    ['c', 10, 1],
    ['a', 20, 1],
    ['c', 2, 2],
  ]);
  expect(api.rows.map((r) => [r.id, r.sort_order])).toEqual([
    ['a', 0],
    ['b', 1],
    ['c', 2],
  ]);
  await page.reload();
  await expect.poll(() => labels(page)).toEqual(['Alpha', 'Bravo', 'Charlie']);
  expect(errors).toEqual([]);
});
