// The agency's own log on its Changes & publish page (GET /v1/audit, with X-Tenant): who changed what, and why, read
// only. The product build against mocked endpoints.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = `#/agency/${T1}/publish`;
const row = (id: string, over: object = {}) => ({
  id, tenant: T1, at: '2026-12-24T17:00:00Z', by_operator: false, actor: 'p-7', actor_email: null,
  action: 'settings.set', object: 'locale.time_zone', from: 'UTC', to: 'Europe/Paris', reason: 'Our office moved', reason_generated: false, ...over,
});
type Ask = { path: string; query: string; tenant?: string };

async function serve(page: Page, answer: (q: URLSearchParams) => { status: number; json: unknown }) {
  const asks: Ask[] = [];
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 0, items: [] } }));
  await page.route(/\/v1\/(platform\/)?audit/, async (r) => {
    const u = new URL(r.request().url());
    asks.push({ path: u.pathname, query: u.search, tenant: r.request().headers()['x-tenant'] });
    const a = answer(u.searchParams);
    await r.fulfill({ status: a.status, json: a.json });
  });
  return asks;
}
const box = (page: Page) => page.locator('[data-section="agency-activity"]');

test("the agency's own log, for this agency: GET /v1/audit with X-Tenant, no choice of agency, no Where column", async ({ page }) => {
  const asks = await serve(page, () => ({ status: 200, json: { items: [
    row('a2'),
    row('a1', { by_operator: true, actor: 'op-1', actor_email: 'ops@example.test', action: 'tenant.set_status', object: 'tenant', from: { suspended: true }, to: { suspended: false }, reason: 'Paid' }),
  ], next: null } }));
  await open(page, LIVE, at, 1280);
  await expect(box(page).getByRole('heading')).toHaveText('Who changed what, and why');
  await expect(box(page).locator('tr[data-audit="a2"]')).toContainText('Someone of the agency (p-7)');
  await expect(box(page).locator('tr[data-audit="a2"]')).toContainText('Changed a setting');
  await expect(box(page).locator('tr[data-audit="a2"]')).toContainText('Our office moved');
  await expect(box(page).locator('tr[data-audit="a1"]')).toContainText('ops@example.test');
  await expect(box(page).getByLabel('Show')).toHaveCount(0);
  await expect(box(page).locator('th', { hasText: 'Where' })).toHaveCount(0);
  expect(asks).toEqual([{ path: '/v1/audit', query: '', tenant: T1 }]);
});

test('older rows through before=next, the same as the platform log', async ({ page }) => {
  const asks = await serve(page, (q) => ({ status: 200, json: q.get('before') ? { items: [], next: null } : { items: [row('a2')], next: 'c1' } }));
  await open(page, LIVE, at, 1280);
  await box(page).getByRole('button', { name: 'Show older' }).click();
  await expect(box(page)).toContainText('Nothing older.');
  expect(asks.map((a) => a.query)).toEqual(['', '?before=c1']);
});

test('someone the route refuses sees no row, only that their role cannot see it', async ({ page }) => {
  await serve(page, () => ({ status: 403, json: { code: 'access.denied', params: {}, status: 403 } }));
  await open(page, LIVE, at, 1280);
  await expect(box(page).getByRole('alert')).toHaveText("Your role can't see this.");
  await expect(box(page).locator('tr[data-audit]')).toHaveCount(0);
});

test("the fixtures build shows this agency's rows of the fixture log only, and asks no server", async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  await expect(box(page).locator('tr[data-audit]')).toHaveCount(1);
  await expect(box(page)).toContainText('None given: the platform wrote one.');
  await expect(box(page).locator('details.support').last()).toContainText('Changed: locale.time_zone');
  expect(asked).toEqual([]);
});

const T2 = '00000000-0000-4000-8000-00000000a002';
for (const late of ['first page', 'older page'] as const)
  test(`an agency switch: the last agency's ${late}, answered after it, shows nothing in the next one's log`, async ({ page }) => {
    let release = () => {};
    const held = new Promise<void>((r) => (release = r));
    await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 0, items: [] } }));
    await page.route('**/v1/audit*', async (r) => {
      const q = new URL(r.request().url()).searchParams;
      if (r.request().headers()['x-tenant'] === T2) return r.fulfill({ json: { items: [row('b1', { tenant: T2 })], next: null } });
      if (late === 'older page' && !q.get('before')) return r.fulfill({ json: { items: [row('a1')], next: 'c1' } });
      await held;
      await r.fulfill({ json: { items: [row('a-late')], next: null } });
    });
    await open(page, LIVE, at, 1280);
    if (late === 'older page') await box(page).getByRole('button', { name: 'Show older' }).click();
    await page.evaluate((h) => (location.hash = h), at.replace(T1, T2));
    await expect(box(page).locator('tr[data-audit="b1"]')).toBeVisible();
    release();
    await page.waitForTimeout(300);
    await expect(box(page).locator('tr[data-audit]')).toHaveCount(1);
  });
