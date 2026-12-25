// The agency's own view of support access, in People & access: GET /v1/support-grants and POST .../{id}/end, with the
// token and X-Tenant. The product build against mocked endpoints, then the fixtures build.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = `#/agency/${T1}/support`;
const grant = (id: string, over: object = {}) => ({
  tenant: T1, id, state: 'live', reason: 'A report will not open', minutes: 30, needs_second: false, requested_by: 'op-2', requested_email: 'support@example.test',
  requested_at: '2026-12-24T09:00:00Z', lapses_at: '2026-12-24T10:00:00Z', approved_by: null, approved_email: null, starts_at: '2026-12-24T09:00:00Z',
  ends_at: '2026-12-24T09:30:00Z', ended_at: null, ended_by: null, ended_by_operator: null, ...over,
});
const LIST = { items: [grant('g-live'), grant('g-wait', { state: 'waiting', minutes: 120, needs_second: true, starts_at: null, ends_at: null }), grant('g-over', { state: 'over' })] };
type Ask = { method: string; path: string; body: unknown; auth?: string; tenant?: string };

async function serve(page: Page, answer: () => { status: number; json: unknown } = () => ({ status: 200, json: grant('g-live', { state: 'revoked' }) })) {
  const asks: Ask[] = [];
  await page.route(/\/v1\/support-grants/, async (r) => {
    const q = r.request();
    asks.push({ method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON(), auth: q.headers().authorization, tenant: q.headers()['x-tenant'] });
    if (q.method() === 'GET') return r.fulfill({ json: LIST });
    const a = answer();
    await r.fulfill({ status: a.status, json: a.json });
  });
  return asks;
}
const row = (page: Page, id: string) => page.locator(`tr[data-grant="${id}"]`);

test('who asked, why, for how long and its state, in UTC; only a waiting or open grant can be ended', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'g-live')).toContainText('support@example.test');
  await expect(row(page, 'g-live')).toContainText('A report will not open');
  await expect(row(page, 'g-live')).toContainText('Open now for 30 min');
  await expect(row(page, 'g-live')).toContainText(/Open until .* UTC/);
  await expect(row(page, 'g-wait')).toContainText(/Lapses .* UTC unless approved/);
  await expect(row(page, 'g-wait').getByRole('button', { name: 'End it' })).toBeVisible();
  await expect(row(page, 'g-over').getByRole('button', { name: 'End it' })).toHaveCount(0);
  expect(asks).toEqual([{ method: 'GET', path: '/v1/support-grants', body: null, auth: 'Bearer test-token', tenant: T1 }]);
});

test('ending one: with no reason sends {}, with one sends it; for this agency; then the list is read again', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(2);
  await row(page, 'g-wait').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-wait').getByLabel('Why you end it (optional)').fill('We fixed it ourselves');
  await row(page, 'g-wait').getByRole('button', { name: 'End it' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'POST').map((a) => [a.path, a.body, a.tenant])).toEqual([
    ['/v1/support-grants/g-live/end', {}, T1],
    ['/v1/support-grants/g-wait/end', { reason: 'We fixed it ourselves' }, T1],
  ]);
});

test('a grant that ended meanwhile (404 record.not_found, as the route answers) says so in its own words, and the list is read again', async ({ page }) => {
  const asks = await serve(page, () => ({ status: 404, json: { code: 'record.not_found', params: {}, status: 404 } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await expect(row(page, 'g-live').getByRole('alert')).toHaveText('This grant is no longer open: it ran out or someone ended it. The list is read again.');
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(2);
});

test('someone the route refuses sees why, and no grant', async ({ page }) => {
  await page.route(/\/v1\/support-grants/, (r) => r.fulfill({ status: 403, json: { code: 'access.not_admin', params: {}, status: 403 } }));
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('alert')).toContainText("Your role can't see this.");
  await expect(page.locator('tr[data-grant]')).toHaveCount(0);
});

test('the fixtures build ends one on the page only and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  const live = page.locator('tr[data-grant="00000000-0000-4000-8000-0000000005b1"]');
  await live.getByRole('button', { name: 'End it' }).click();
  await live.getByRole('button', { name: 'End it' }).click();
  await expect(live.locator('.chip')).toHaveText('Ended early');
  await expect(page.locator('tr[data-grant="00000000-0000-4000-8000-0000000005b2"]')).toContainText('Ended by your agency');
  expect(asked).toEqual([]);
});
