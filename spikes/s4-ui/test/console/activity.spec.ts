// The Support & team page's Activity tab: the platform's audit log (GET /v1/platform/audit), newest first, by agency
// or the platform, older pages on demand. The product build against mocked endpoints: the seeded server signs no
// operator token yet.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const NORTH = '00000000-0000-4000-8000-00000000a001';
const LIST = { items: [{ id: NORTH, name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null }] };
const row = (id: string, over: object = {}) => ({
  id, tenant: NORTH, at: '2026-12-24T17:00:00Z', by_operator: true, actor: 'op-1', actor_email: 'ops@example.test',
  action: 'tenant.set_status', object: NORTH, from: { suspended: false }, to: { suspended: true }, reason: 'Unpaid', reason_generated: false, ...over,
});
type Ask = { query: string; auth?: string; tenant?: string };

/** The list, the team, and the log answering `answer` for each query string. */
async function serve(page: Page, answer: (q: URLSearchParams) => { status: number; json: unknown }) {
  const asks: Ask[] = [];
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: LIST }));
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: { items: [] } }));
  await page.route('**/v1/platform/audit**', async (r) => {
    const u = new URL(r.request().url());
    asks.push({ query: u.search, auth: r.request().headers().authorization, tenant: r.request().headers()['x-tenant'] });
    const a = answer(u.searchParams);
    await r.fulfill({ status: a.status, json: a.json });
  });
  return asks;
}
async function activity(page: Page, base = LIVE) {
  await open(page, base, '#/platform/support', 1280);
  await page.getByRole('button', { name: 'Activity' }).click();
  return page.locator('[data-section="activity"]');
}

test('the log reads in words, for no agency: who, where, what, and the reason', async ({ page }) => {
  const asks = await serve(page, () => ({ status: 200, json: { items: [
    row('a2'),
    row('a1', { tenant: null, actor_email: null, actor: 'p-7', action: 'some.new_action', object: 'x', from: null, to: null, reason: 'Changed x', reason_generated: true }),
  ], next: 'c1' } }));
  const box = await activity(page);
  const first = box.locator('tr[data-audit="a2"]');
  await expect(first).toContainText('Dec 24, 2026, 5:00 PM UTC');
  await expect(first).toContainText('ops@example.test');
  await expect(first).toContainText('Served North');
  await expect(first).toContainText('Suspended it or let it back in');
  await expect(first).toContainText('Unpaid');
  // an action the console has no words for shows as sent; a reason the platform wrote says so
  const second = box.locator('tr[data-audit="a1"]');
  await expect(second).toContainText('Someone of the agency (p-7)');
  await expect(second).toContainText('The platform');
  await expect(second).toContainText('some.new_action');
  await expect(second).toContainText('None given: the platform wrote one.');
  await expect(second.locator('details.support').last()).toContainText('Changed x');
  expect(asks[0]).toEqual({ query: '', auth: 'Bearer test-token', tenant: undefined });
});

test('older rows come with before=next and follow; an empty page ends it', async ({ page }) => {
  const asks = await serve(page, (q) => ({ status: 200, json: q.get('before') === 'c2' ? { items: [], next: null } : q.get('before') === 'c1' ? { items: [row('a1')], next: 'c2' } : { items: [row('a2')], next: 'c1' } }));
  const box = await activity(page);
  await box.getByRole('button', { name: 'Show older' }).click();
  await expect(box.locator('tr[data-audit]')).toHaveCount(2);
  await box.getByRole('button', { name: 'Show older' }).click();
  await expect(box).toContainText('Nothing older.');
  await expect(box.getByRole('button', { name: 'Show older' })).toHaveCount(0);
  expect(asks.map((a) => a.query)).toEqual(['', '?before=c1', '?before=c2']);
});

test('one agency or the platform only, through tenant=; a late answer for another choice is dropped', async ({ page }) => {
  const asks = await serve(page, (q) => ({ status: 200, json: { items: [row(q.get('tenant') ?? 'all')], next: null } }));
  await page.route('**/v1/platform/audit', async (r) => { await new Promise((res) => setTimeout(res, 600)); await r.fallback(); });
  const box = await activity(page);
  await box.getByLabel('Show').selectOption('platform');
  await expect(box.locator('tr[data-audit="platform"]')).toBeVisible();
  // the answer for everything comes after, and is not the one shown
  await page.waitForTimeout(800);
  await expect(box.locator('tr[data-audit="all"]')).toHaveCount(0);
  await expect(box.locator('tr[data-audit="platform"]')).toBeVisible();
  await box.getByLabel('Show').selectOption('Served North');
  await expect(box.locator(`tr[data-audit="${NORTH}"]`)).toBeVisible();
  expect(asks.map((a) => a.query).sort()).toEqual(['', `?tenant=${NORTH}`, '?tenant=platform'].sort());
});

test('an older page asked before the choice changed is dropped, not added under the new one', async ({ page }) => {
  await serve(page, (q) => ({ status: 200, json: q.get('before') ? { items: [row('old-all')], next: null } : { items: [row(q.get('tenant') ?? 'all')], next: 'c1' } }));
  await page.route('**/v1/platform/audit?before=*', async (r) => { await new Promise((res) => setTimeout(res, 600)); await r.fallback(); });
  const box = await activity(page);
  await expect(box.locator('tr[data-audit="all"]')).toBeVisible();
  await box.getByRole('button', { name: 'Show older' }).click();
  await box.getByLabel('Show').selectOption('Served North');
  await expect(box.locator(`tr[data-audit="${NORTH}"]`)).toBeVisible();
  // the older page of everything comes after, and is not shown under one agency
  await page.waitForTimeout(800);
  await expect(box.locator('tr[data-audit="old-all"]')).toHaveCount(0);
  await expect(box.locator('tr[data-audit]')).toHaveCount(1);
});

test('a refused log says so', async ({ page }) => {
  await serve(page, () => ({ status: 403, json: { code: 'platform.not_allowed', params: {}, status: 403 } }));
  const box = await activity(page);
  await expect(box.getByRole('alert')).toHaveText("Your role can't see this.");
});

test('the fixtures build reads the fixture log and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  const box = await activity(page, FIXTURES);
  await expect(box.locator('tr[data-audit]')).toHaveCount(3);
  await expect(box).toContainText('Unpaid since November');
  await box.getByLabel('Show').selectOption('Example Tutoring South');
  await expect(box.locator('tr[data-audit]')).toHaveCount(1);
  await expect(box).toContainText('Added the agency');
  expect(asked).toEqual([]);
});
