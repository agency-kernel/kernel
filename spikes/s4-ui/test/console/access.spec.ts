// Support access, on the platform's Support & team page: GET /v1/platform/support, and asking, approving and ending one
// (POST /v1/platform/tenants/{id}/support[/{grant}/countersign|end]). Mocked endpoints: the seeded server signs no
// operator token. Then the fixtures build.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const NORTH = '00000000-0000-4000-8000-00000000a001';
const at = '#/platform/support';
const ME = { id: 'op-me', email: 'ops@example.test' };
const OTHER = { id: 'op-2', email: 'support@example.test' };
const grant = (id: string, by: { id: string; email: string }, over: object = {}) => ({
  id, tenant: NORTH, state: 'waiting', reason: 'A report will not open', minutes: 120, needs_second: true, requested_by: by.id, requested_email: by.email,
  requested_at: '2026-12-24T09:00:00Z', lapses_at: '2026-12-24T10:00:00Z', approved_by: null, approved_email: null, starts_at: null, ends_at: null,
  ended_at: null, ended_by: null, ended_by_operator: null, ...over,
});
const LIST = { items: [grant('g-other', OTHER), grant('g-mine', ME), grant('g-live', OTHER, { state: 'live', ends_at: '2026-12-24T11:00:00Z', approved_email: ME.email })] };
type Ask = { method: string; path: string; body: unknown; tenant?: string };

async function serve(page: Page, role: string, answer: (a: Ask) => { status: number; json: unknown } = () => ({ status: 200, json: LIST.items[0] })) {
  const asks: Ask[] = [];
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: { items: [{ id: NORTH, name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null }] } }));
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: { items: [{ ...ME, role, created_at: '2026-11-02T09:00:00Z', you: true }] } }));
  await page.route(/\/v1\/platform\/(support|tenants\/[^/]+\/support)/, async (r) => {
    const q = r.request();
    const a: Ask = { method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON(), tenant: q.headers()['x-tenant'] };
    asks.push(a);
    if (a.method === 'GET') return r.fulfill({ json: LIST });
    const x = answer(a);
    await r.fulfill({ status: x.status, json: x.json });
  });
  return asks;
}
async function tab(page: Page) {
  await open(page, LIVE, at, 1280);
  await page.getByRole('button', { name: 'Support access' }).click();
}
const row = (page: Page, id: string) => page.locator(`tr[data-grant="${id}"]`);
const posts = (asks: Ask[]) => asks.filter((a) => a.method === 'POST').map((a) => [a.path, a.body, a.tenant]);

test('every grant with its agency, state, reason and who; your own waiting one names who must approve it', async ({ page }) => {
  await serve(page, 'support');
  await tab(page);
  await expect(row(page, 'g-other')).toContainText('Served North');
  await expect(row(page, 'g-other')).toContainText('Waiting for a second operator');
  await expect(row(page, 'g-other')).toContainText('A report will not open');
  await expect(row(page, 'g-other')).toContainText('Asked by support@example.test');
  await expect(row(page, 'g-mine')).toContainText('Yours: another operator must approve it');
  await expect(row(page, 'g-mine').getByRole('button', { name: 'Approve' })).toHaveCount(0);
  await expect(row(page, 'g-live')).toContainText(/Open until .* UTC/);
  await expect(row(page, 'g-other')).toContainText(/Lapses .* UTC unless approved/);
  await expect(row(page, 'g-live')).toContainText('Approved by ops@example.test');
});

test('ask for access: one POST for that agency, minutes and reason, for no X-Tenant; then the list is read again', async ({ page }) => {
  const asks = await serve(page, 'support');
  await tab(page);
  await page.getByRole('combobox', { name: 'Agency', exact: true }).selectOption(NORTH);
  await page.getByLabel('Minutes').fill('45');
  await expect(page.getByRole('button', { name: 'Ask', exact: true })).toBeDisabled();
  await page.getByLabel("Reason (the agency's admins see it)").fill('A parent cannot open a report');
  await page.getByRole('button', { name: 'Ask', exact: true }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(2);
  expect(posts(asks)).toEqual([[`/v1/platform/tenants/${NORTH}/support`, { minutes: 45, reason: 'A parent cannot open a report' }, undefined]]);
  await expect(page.getByLabel('Minutes')).toHaveValue('30');
});

test("approve another operator's request and end a live one, each with its own reason", async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await tab(page);
  await row(page, 'g-other').getByRole('button', { name: 'Approve' }).click();
  await expect(row(page, 'g-other').getByRole('button', { name: 'Approve' })).toBeDisabled();
  await row(page, 'g-other').getByLabel('Why you approve it').fill('Checked with the agency');
  await row(page, 'g-other').getByRole('button', { name: 'Approve' }).click();
  await expect.poll(() => posts(asks).length).toBe(1);
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-live').getByLabel('Why you end it').fill('Done');
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await expect.poll(() => posts(asks)).toEqual([
    [`/v1/platform/tenants/${NORTH}/support/g-other/countersign`, { reason: 'Checked with the agency' }, undefined],
    [`/v1/platform/tenants/${NORTH}/support/g-live/end`, { reason: 'Done' }, undefined],
  ]);
});

test('refusals in words: too many minutes names the most; a request no longer waiting, or a grant no longer open, reads the list again', async ({ page }) => {
  const asks = await serve(page, 'support', (a) => (a.path.endsWith('/support') ? { status: 422, json: { code: 'field.above_max', params: { field: 'minutes', max: 480 }, status: 422 } }
    : a.path.endsWith('/end') ? { status: 403, json: { code: 'platform.no_grant', params: {}, status: 403 } } : { status: 409, json: { code: 'platform.grant_not_waiting', params: {}, status: 409 } }));
  await tab(page);
  await page.getByRole('combobox', { name: 'Agency', exact: true }).selectOption(NORTH);
  await page.getByLabel('Minutes').fill('900');
  await page.getByLabel("Reason (the agency's admins see it)").fill('x');
  await page.getByRole('button', { name: 'Ask', exact: true }).click();
  await expect(page.locator('form.access-ask').getByRole('alert')).toHaveText('At most 480 minutes.');
  await expect(page.getByLabel('Minutes')).toHaveValue('900');
  await row(page, 'g-other').getByRole('button', { name: 'Approve' }).click();
  await row(page, 'g-other').getByLabel('Why you approve it').fill('x');
  await row(page, 'g-other').getByRole('button', { name: 'Approve' }).click();
  await expect(row(page, 'g-other').getByRole('alert')).toHaveText('This request no longer waits for approval. The list is read again.');
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(2);
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-live').getByLabel('Why you end it').fill('x');
  await row(page, 'g-live').getByRole('button', { name: 'End it' }).click();
  await expect(row(page, 'g-live').getByRole('alert')).toHaveText('This grant is no longer open: it ran out or someone ended it. The list is read again.');
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(3);
});

test('a read-only operator sees the grants and nothing to ask, approve or end with', async ({ page }) => {
  await serve(page, 'read_only');
  await tab(page);
  await expect(row(page, 'g-other')).toContainText('A report will not open');
  await expect(page.locator('form.access-ask')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^(Approve|End it)$/ })).toHaveCount(0);
});

test('the fixtures build changes the shown rows only and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  await page.getByRole('button', { name: 'Support access' }).click();
  const waiting = page.locator('tr[data-grant="00000000-0000-4000-8000-0000000005a1"]');
  await waiting.getByRole('button', { name: 'Approve' }).click();
  await waiting.getByLabel('Why you approve it').fill('x');
  await waiting.getByRole('button', { name: 'Approve' }).click();
  await expect(waiting).toContainText('Open now');
  expect(asked).toEqual([]);
});
