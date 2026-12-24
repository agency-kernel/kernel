// The platform's agencies page: suspending an agency and letting it back in (PUT /v1/platform/tenants/{id}/status),
// by a platform admin only, with a reason. The product build against mocked endpoints: the seeded server signs no
// operator token yet.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const NORTH = '00000000-0000-4000-8000-00000000a001';
const WEST = '00000000-0000-4000-8000-00000000a003';
const LIST = {
  items: [
    { id: NORTH, name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null },
    { id: WEST, name: 'Served West', environment: 'production', placement: 'shared', suspended: true, suspended_at: '2026-12-20T16:45:00Z' },
  ],
};
const team = (role: string) => ({ items: [{ id: 'op', email: 'ops@example.test', role, created_at: '2026-11-02T09:00:00Z', you: true }] });
type Put = { url: string; body: unknown; auth?: string; tenant?: string };

/** The list, the team with the asker in `role`, and the status route answering `answer` (the row as it now is). */
async function serve(page: Page, role: string | null, answer: (body: { suspended: boolean }, id: string) => { status: number; json: unknown }) {
  const puts: Put[] = [];
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: LIST }));
  await page.route('**/v1/platform/operators**', (r) => (role ? r.fulfill({ json: team(role) }) : r.fulfill({ status: 403, json: { code: 'platform.not_allowed', params: {}, status: 403 } })));
  await page.route('**/v1/platform/tenants/*/status', async (r) => {
    const body = r.request().postDataJSON();
    const id = decodeURIComponent(r.request().url().split('/').at(-2) ?? '');
    puts.push({ url: new URL(r.request().url()).pathname, body, auth: r.request().headers().authorization, tenant: r.request().headers()['x-tenant'] });
    await new Promise((res) => setTimeout(res, 300));
    const a = answer(body, id);
    await r.fulfill({ status: a.status, json: a.json });
  });
  return puts;
}
const asNow = (body: { suspended: boolean }, id: string) => ({
  status: 200,
  json: { ...LIST.items.find((x) => x.id === id), suspended: body.suspended, suspended_at: body.suspended ? '2026-12-24T17:00:00Z' : null },
});
const row = (page: Page, id: string) => page.locator(`tr[data-tenant="${id}"]`);
const form = (page: Page, id: string) => page.locator(`tr[data-change="${id}"]`);

test('a platform admin suspends an agency with a reason: one PUT, for no agency, and the row shows it', async ({ page }) => {
  const puts = await serve(page, 'platform_admin', asNow);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await expect(form(page, NORTH)).toContainText('Nobody at Served North can sign in, and its reminders and messages stop, until you let it back in.');
  const confirm = form(page, NORTH).getByRole('button', { name: 'Suspend Served North' });
  // no reason, no change
  await expect(confirm).toBeDisabled();
  await form(page, NORTH).getByLabel('Reason').fill('  Unpaid since November  ');
  await confirm.click();
  await expect(row(page, NORTH).locator('.chip.status-suspended')).toHaveText('Suspended since Dec 24, 2026');
  await expect(row(page, NORTH).getByRole('button', { name: 'Let back in' })).toBeVisible();
  await expect(form(page, NORTH)).toHaveCount(0);
  expect(puts).toEqual([{ url: `/v1/platform/tenants/${NORTH}/status`, body: { suspended: true, reason: 'Unpaid since November' }, auth: 'Bearer test-token', tenant: undefined }]);
});

test("after a change, the agency's card and the list, there and back, show it as the server answered", async ({ page }) => {
  await serve(page, 'platform_admin', asNow);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await form(page, NORTH).getByLabel('Reason').fill('Unpaid');
  await form(page, NORTH).getByRole('button', { name: 'Suspend Served North' }).click();
  await expect(row(page, NORTH).locator('.chip.status-suspended')).toBeVisible();
  await row(page, NORTH).getByRole('link', { name: 'Served North' }).click();
  await expect(page.locator('[data-card="home"] .chip.status-suspended')).toHaveText('Suspended since Dec 24, 2026');
  await page.goBack();
  await expect(row(page, NORTH).locator('.chip.status-suspended')).toHaveText('Suspended since Dec 24, 2026');
  await expect(row(page, NORTH).getByRole('button', { name: 'Let back in' })).toBeVisible();
});

test('while a change is being sent, no other row can be opened, so its answer is the one shown', async ({ page }) => {
  await serve(page, 'platform_admin', () => ({ status: 403, json: { code: 'platform.not_allowed', params: {}, status: 403 } }));
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await form(page, NORTH).getByLabel('Reason').fill('Unpaid');
  await form(page, NORTH).getByRole('button', { name: 'Suspend Served North' }).click();
  await expect(row(page, WEST).getByRole('button', { name: 'Let back in' })).toBeDisabled();
  await expect(form(page, NORTH).getByRole('alert')).toHaveText("Your role can't change this.");
  await expect(row(page, WEST).getByRole('button', { name: 'Let back in' })).toBeEnabled();
});

test('a suspended agency is let back in the same way', async ({ page }) => {
  const puts = await serve(page, 'platform_admin', asNow);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, WEST).getByRole('button', { name: 'Let back in' }).click();
  await expect(form(page, WEST)).toContainText('The people of Served West can sign in again.');
  await form(page, WEST).getByLabel('Reason').fill('Paid');
  await form(page, WEST).getByRole('button', { name: 'Let Served West back in' }).click();
  await expect(row(page, WEST).locator('.chip.status-live')).toHaveText('Live');
  expect(puts.map((p) => p.body)).toEqual([{ suspended: false, reason: 'Paid' }]);
});

test('two clicks on the confirm button send one change', async ({ page }) => {
  const puts = await serve(page, 'platform_admin', asNow);
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await form(page, NORTH).getByLabel('Reason').fill('Unpaid');
  const confirm = form(page, NORTH).getByRole('button', { name: 'Suspend Served North' });
  // both in one tick, before the page has drawn the button disabled
  await confirm.evaluate((b: HTMLButtonElement) => {
    b.click();
    b.click();
  });
  await expect(row(page, NORTH).locator('.chip.status-suspended')).toBeVisible();
  expect(puts).toHaveLength(1);
});

test('a refused change says why, and the row stays as the server last said', async ({ page }) => {
  await serve(page, 'platform_admin', () => ({ status: 403, json: { code: 'platform.not_allowed', params: {}, status: 403 } }));
  await open(page, LIVE, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await form(page, NORTH).getByLabel('Reason').fill('Unpaid');
  await form(page, NORTH).getByRole('button', { name: 'Suspend Served North' }).click();
  await expect(form(page, NORTH).getByRole('alert')).toHaveText("Your role can't change this.");
  await expect(row(page, NORTH).locator('.chip.status-live')).toHaveText('Live');
});

for (const [who, role] of [['support', 'support'], ['read only', 'read_only'], ['an unreadable team', null]] as const)
  test(`${who}: the list, and no way to suspend or let back in`, async ({ page }) => {
    const puts = await serve(page, role, asNow);
    await open(page, LIVE, '#/platform/agencies', 1280);
    await expect(page.getByRole('table').locator('tbody tr')).toHaveCount(2);
    await expect(page.getByRole('button', { name: /Suspend|Let back in/ })).toHaveCount(0);
    expect(puts).toEqual([]);
  });

test('fixtures build: a change shows on the page and reaches no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => r.url().includes('/v1/') && asked.push(r.url()));
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await row(page, NORTH).getByRole('button', { name: 'Suspend' }).click();
  await form(page, NORTH).getByLabel('Reason').fill('Trying it out');
  await form(page, NORTH).getByRole('button', { name: /^Suspend Example Tutoring North$/ }).click();
  await expect(row(page, NORTH).locator('.chip.status-suspended')).toBeVisible();
  expect(asked).toEqual([]);
});
