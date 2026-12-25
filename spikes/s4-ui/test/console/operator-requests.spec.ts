// Who runs the platform, asked for and approved by two admins (ADR 029 item 1): GET/POST /v1/platform/operator-requests,
// .../{id}/countersign and .../end, with the operator's token and no X-Tenant. The product build against mocked endpoints,
// then the fixtures build.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const at = '#/platform/support';
const ME = 'op-1';
const TEAM = { items: [
  { id: ME, email: 'ops@example.test', role: 'platform_admin', created_at: '2026-11-02T09:00:00Z', you: true },
  { id: 'op-2', email: 'admin2@example.test', role: 'platform_admin', created_at: '2026-11-03T09:00:00Z', you: false },
  { id: 'op-3', email: 'support@example.test', role: 'support', created_at: '2026-11-20T14:30:00Z', you: false },
] };
const ask = (id: string, over: object = {}) => ({
  id, kind: 'add', state: 'waiting', operator: null, email: 'new@example.test', role: 'support', reason: 'Evenings', requested_by: 'op-2', requested_email: 'admin2@example.test',
  requested_at: '2026-12-24T09:00:00Z', lapses_at: '2026-12-26T09:00:00Z', approved_by: null, approved_email: null, approved_at: null, ended_at: null, ended_by: null, used_at: null, ...over,
});
const LIST = { items: [ask('r-other'), ask('r-live', { state: 'live', email: 'joining@example.test', approved_by: 'op-2', approved_email: 'admin2@example.test', approved_at: '2026-12-24T10:00:00Z' }), ask('r-mine', { requested_by: ME, requested_email: 'ops@example.test', email: 'audit2@example.test', role: 'read_only' }), ask('r-done', { kind: 'remove', state: 'used', operator: 'op-9', email: 'old@example.test', used_at: '2026-12-23T10:00:00Z' })] };
type Ask = { method: string; path: string; body: unknown; tenant?: string };

async function serve(page: Page, role = 'platform_admin', answer: (a: Ask) => { status: number; json: unknown } = () => ({ status: 201, json: ask('r-new') })) {
  const asks: Ask[] = [];
  await page.route(/\/v1\/platform\/operators$/, (r) => (asks.push({ method: 'TEAM', path: '', body: null }), r.fulfill({ json: { items: TEAM.items.map((o) => (o.you ? { ...o, role } : o)) } })));
  await page.route(/\/v1\/platform\/(support|audit)/, (r) => r.fulfill({ json: { items: [] } }));
  await page.route(/\/v1\/platform\/operator-requests/, async (r) => {
    const q = r.request();
    const a = { method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON(), tenant: q.headers()['x-tenant'] };
    asks.push(a);
    if (a.method === 'GET') return r.fulfill({ json: LIST });
    const x = answer(a);
    await r.fulfill({ status: x.status, json: x.json });
  });
  return asks;
}
const card = (page: Page) => page.locator('[data-section="operator-requests"]');
const row = (page: Page, id: string) => page.locator(`tr[data-request="${id}"]`);
const posts = (asks: Ask[]) => asks.filter((a) => a.method === 'POST').map((a) => [a.path, a.body, a.tenant]);
const gets = (asks: Ask[]) => asks.filter((a) => a.method === 'GET').length;

test('each request: what it changes, its state, why, who asked, and when it lapses in UTC', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'r-other').locator('th')).toHaveText('Add new@example.test as Support');
  await expect(row(page, 'r-other')).toContainText('Waiting for a second administrator');
  await expect(row(page, 'r-other')).toContainText('admin2@example.test');
  await expect(row(page, 'r-other')).toContainText(/Lapses .* UTC/);
  await expect(row(page, 'r-done').locator('th')).toHaveText('Take old@example.test (Support) off');
  await expect(row(page, 'r-done').getByRole('button')).toHaveCount(0);
  // your own request waits for another admin; you may still take it back
  await expect(row(page, 'r-mine')).toContainText('Yours: another operator must approve it');
  await expect(row(page, 'r-mine').getByRole('button', { name: 'Approve' })).toHaveCount(0);
  await expect(row(page, 'r-mine').getByRole('button', { name: 'Take it back' })).toBeVisible();
  // an approved invitation carries the link to hand over; nothing else does
  await expect(row(page, 'r-live').getByLabel('The link to hand to joining@example.test')).toHaveValue(/#\/platform\/join\/r-live$/);
  await expect(page.getByLabel(/The link to hand to/)).toHaveCount(1);
});

test('an admin invites, removes, approves and takes back, each with a reason, with no X-Tenant; then both lists are read again', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  const c = card(page);
  await c.getByLabel('Their address').fill('new2@example.test');
  await c.getByRole('combobox', { name: 'Role', exact: true }).selectOption('read_only');
  await c.locator('form').nth(0).getByLabel('Why').fill('The yearly review');
  // sent twice in one tick, before the button can turn off: the second sends nothing
  await c.locator('form').nth(0).evaluate((f: HTMLFormElement) => (f.requestSubmit(), f.requestSubmit()));
  await expect.poll(() => gets(asks)).toBe(2);
  // a removal can take effect at once: the team is read again too
  await expect.poll(() => asks.filter((a) => a.method === 'TEAM').length).toBe(2);
  await c.getByRole('combobox', { name: 'Who', exact: true }).selectOption({ label: 'support@example.test · Support' });
  await expect(c.locator('form').nth(1)).toContainText('Anyone else leaves at once.');
  await c.locator('form').nth(1).getByLabel('Why').fill('Left the team');
  await c.locator('form').nth(1).getByRole('button', { name: 'Ask' }).click();
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await row(page, 'r-other').getByLabel('Why you approve it').fill('Agreed');
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await row(page, 'r-mine').getByRole('button', { name: 'Take it back' }).click();
  await row(page, 'r-mine').getByLabel('Why you take it back').fill('Not needed');
  await row(page, 'r-mine').getByRole('button', { name: 'Take it back' }).click();
  await expect.poll(() => posts(asks)).toEqual([
    ['/v1/platform/operator-requests', { email: 'new2@example.test', role: 'read_only', reason: 'The yearly review' }, undefined],
    ['/v1/platform/operator-requests', { operator: 'op-3', reason: 'Left the team' }, undefined],
    ['/v1/platform/operator-requests/r-other/countersign', { reason: 'Agreed' }, undefined],
    ['/v1/platform/operator-requests/r-mine/end', { reason: 'Not needed' }, undefined],
  ]);
  // the one signed in cannot be picked for removal
  await expect(c.getByRole('combobox', { name: 'Who', exact: true }).locator('option')).toHaveText(['—', 'admin2@example.test · Platform administrator', 'support@example.test · Support']);
});

test('refusals in words: an address already on the team, the last admins, and a request no longer open reads the list again', async ({ page }) => {
  const asks = await serve(page, 'platform_admin', (a) => (a.path.endsWith('/countersign') ? { status: 409, json: { code: 'platform.grant_not_waiting', params: {}, status: 409 } }
    : (a.body as { operator?: string }).operator ? { status: 409, json: { code: 'platform.last_admins', params: {}, status: 409 } } : { status: 409, json: { code: 'platform.operator_exists', params: {}, status: 409 } }));
  await open(page, LIVE, at, 1280);
  const c = card(page);
  await c.getByLabel('Their address').fill('support@example.test');
  await c.getByRole('combobox', { name: 'Role', exact: true }).selectOption('support');
  await c.locator('form').nth(0).getByLabel('Why').fill('x');
  await c.locator('form').nth(0).getByRole('button', { name: 'Ask' }).click();
  await expect(c.locator('form').nth(0).getByRole('alert')).toHaveText('This address already belongs to an operator.');
  await expect(c.getByLabel('Their address')).toHaveValue('support@example.test');
  await c.getByRole('combobox', { name: 'Who', exact: true }).selectOption({ label: 'admin2@example.test · Platform administrator' });
  await c.locator('form').nth(1).getByLabel('Why').fill('x');
  await c.locator('form').nth(1).getByRole('button', { name: 'Ask' }).click();
  await expect(c.locator('form').nth(1).getByRole('alert')).toHaveText('Two platform administrators must remain: this one cannot leave now.');
  expect(gets(asks)).toBe(1);
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await row(page, 'r-other').getByLabel('Why you approve it').fill('x');
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await expect(row(page, 'r-other').getByRole('alert')).toHaveText('This request is no longer open: someone acted on it or it lapsed. The list is read again.');
  await expect.poll(() => gets(asks)).toBe(2);
});

test('an approved invitation can still be taken back; one\'s own request and a removal one is in are refused in words', async ({ page }) => {
  await serve(page, 'platform_admin', (a) => (a.path.endsWith('/end') ? { status: 403, json: { code: 'platform.not_allowed', params: {}, status: 403 } } : { status: 409, json: { code: 'platform.own_request', params: {}, status: 409 } }));
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'r-live')).toContainText('Approved, not joined yet');
  await expect(row(page, 'r-live').getByRole('button', { name: 'Approve' })).toHaveCount(0);
  await row(page, 'r-live').getByRole('button', { name: 'Take it back' }).click();
  await row(page, 'r-live').getByLabel('Why you take it back').fill('x');
  await row(page, 'r-live').getByRole('button', { name: 'Take it back' }).click();
  await expect(row(page, 'r-live').getByRole('alert')).toHaveText('Someone being taken off cannot take the request back.');
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await row(page, 'r-other').getByLabel('Why you approve it').fill('x');
  await row(page, 'r-other').getByRole('button', { name: 'Approve' }).click();
  await expect(row(page, 'r-other').getByRole('alert')).toHaveText('You asked for it: another administrator must approve it.');
});

for (const role of ['support', 'read_only'])
  test(`a ${role} operator sees the requests and cannot ask or act`, async ({ page }) => {
    await serve(page, role);
    await open(page, LIVE, at, 1280);
    await expect(row(page, 'r-other')).toBeVisible();
    await expect(card(page).locator('form')).toHaveCount(0);
    await expect(card(page).getByRole('button')).toHaveCount(0);
  });

test('the fixtures build asks on the page only and calls no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  const c = card(page);
  await expect(c.locator('tbody tr')).toHaveCount(4);
  await c.getByLabel('Their address').fill('new3@example.test');
  await c.getByRole('combobox', { name: 'Role', exact: true }).selectOption('support');
  await c.locator('form').nth(0).getByLabel('Why').fill('Evenings');
  await c.locator('form').nth(0).getByRole('button', { name: 'Ask' }).click();
  await expect(c.locator('tbody tr').first().locator('th')).toHaveText('Add new3@example.test as Support');
  expect(asked).toEqual([]);
});
