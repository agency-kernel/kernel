// The platform's values (Limits): GET /v1/platform/values, and PATCH with {version, values, reason} by a platform
// admin. The product build against mocked endpoints (the seeded server signs no operator token), then the fixtures.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const at = '#/platform/limits';
const item = (key: string, over: object) => ({ key, type: 'int', label: `Label of ${key}`, secret: false, value: 10, default: 10, set: false, min: 1, max: 100, options: [], ceiling: false, editable: true, ...over });
const DOC = { version: 3, items: [
  item('files.max_bytes', { value: 50, set: true, ceiling: true }),
  item('identity.self_signup', { type: 'bool', value: false, default: false, min: null, max: null }),
  item('ai.simulator_key', { type: 'text', secret: true, value: null, default: null, min: null, max: null, editable: false }),
  item('identity.jwks_cache_seconds', { editable: false }),
  item('messaging.inbox_channels', { type: 'text_list', value: ['in_app'], default: ['in_app'], min: null, max: null }),
] };
const team = (role: string) => ({ items: [{ id: 'op', email: 'ops@example.test', role, created_at: '2026-11-02T09:00:00Z', you: true }] });
type Ask = { method: string; body: unknown; auth?: string; tenant?: string };

async function serve(page: Page, role: string, answer: (body: { values: Record<string, unknown> }) => { status: number; json: unknown } = (b) => ({ status: 200, json: { version: 4, items: DOC.items.map((x) => (x.key in b.values ? { ...x, value: b.values[x.key] ?? x.default, set: b.values[x.key] !== null } : x)) } })) {
  const asks: Ask[] = [];
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: team(role) }));
  await page.route('**/v1/platform/values', async (r) => {
    const q = r.request();
    asks.push({ method: q.method(), body: q.postDataJSON(), auth: q.headers().authorization, tenant: q.headers()['x-tenant'] });
    if (q.method() === 'GET') return r.fulfill({ json: DOC });
    const a = answer(q.postDataJSON());
    await r.fulfill({ status: a.status, json: a.json });
  });
  return asks;
}
const row = (page: Page, k: string) => page.locator(`tr[data-key="${k}"]`);
const save = (page: Page) => page.getByRole('button', { name: /^Save \d+ changes$/ });

test('each value with its default, bounds and ceiling; a secret shows none; for no agency, with the token', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'files.max_bytes')).toContainText('50');
  await expect(row(page, 'files.max_bytes')).toContainText('From 1 to 100');
  await expect(row(page, 'files.max_bytes').locator('.chip')).toHaveText(['Set for the platform', 'Ceiling']);
  await expect(row(page, 'identity.self_signup').locator('td').first()).toHaveText('No');
  await expect(row(page, 'ai.simulator_key')).toContainText('Secret: never shown');
  await expect(row(page, 'ai.simulator_key')).toContainText("Set in the servers' own configuration");
  await expect(row(page, 'identity.jwks_cache_seconds')).toContainText('Servers read this when they start');
  await expect(row(page, 'messaging.inbox_channels')).toContainText('This page cannot change this kind of value yet');
  expect(asks[0]).toEqual({ method: 'GET', body: null, auth: 'Bearer test-token', tenant: undefined });
});

test('a platform admin changes two values and takes one away, with a reason: one PATCH from the version read', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  await row(page, 'files.max_bytes').getByRole('checkbox', { name: 'Go back to the default' }).check();
  await row(page, 'identity.self_signup').getByLabel('New value').selectOption('true');
  await expect(save(page)).toBeDisabled(); // no reason yet
  await page.getByLabel("Reason (kept in the platform's activity)").fill('Open sign-up for the pilot');
  await save(page).click();
  await expect(row(page, 'identity.self_signup').locator('td').first()).toContainText('Yes');
  await expect(row(page, 'files.max_bytes').locator('td').first()).toHaveText('10Ceiling');
  expect(asks.filter((a) => a.method === 'PATCH')).toEqual([{ method: 'PATCH', body: { version: 3, values: { 'files.max_bytes': null, 'identity.self_signup': true }, reason: 'Open sign-up for the pilot' }, auth: 'Bearer test-token', tenant: undefined }]);
  await expect(page.getByLabel("Reason (kept in the platform's activity)")).toHaveValue('');
});

for (const typed of ['1.5', '5e'])
test(`what is not a value of its kind cannot be sent: ${typed}`, async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  await row(page, 'files.max_bytes').getByLabel('New value').fill(typed);
  await page.getByLabel("Reason (kept in the platform's activity)").fill('x');
  await expect(row(page, 'files.max_bytes')).toContainText('Not a value of this kind');
  await expect(save(page)).toBeDisabled();
  expect(asks.filter((a) => a.method === 'PATCH')).toEqual([]);
});

test('a change from an older version is refused in words, keeps what was typed, and reads the values again', async ({ page }) => {
  const asks = await serve(page, 'platform_admin', () => ({ status: 409, json: { code: 'record.stale', params: {}, status: 409 } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'files.max_bytes').getByLabel('New value').fill('60');
  await page.getByLabel("Reason (kept in the platform's activity)").fill('More room');
  await save(page).click();
  await expect(page.getByRole('alert')).toContainText('Someone changed these values since you opened the page.');
  await expect(row(page, 'files.max_bytes').getByLabel('New value')).toHaveValue('60');
  await page.getByRole('button', { name: 'Read them again' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(2);
});

test('out of range names the setting', async ({ page }) => {
  await serve(page, 'platform_admin', () => ({ status: 422, json: { code: 'config.out_of_range', params: { key: 'files.max_bytes' }, status: 422 } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'files.max_bytes').getByLabel('New value').fill('500');
  await page.getByLabel("Reason (kept in the platform's activity)").fill('x');
  await save(page).click();
  await expect(page.getByRole('alert')).toHaveText('files.max_bytes is outside what it allows.');
});

test('support and read-only operators see the values and nothing to change them with', async ({ page }) => {
  await serve(page, 'support');
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'files.max_bytes')).toContainText('50');
  await expect(page.getByText('Only a platform admin can change these.')).toBeVisible();
  await expect(page.getByLabel('New value')).toHaveCount(0);
  await expect(save(page)).toHaveCount(0);
});

test('the fixtures build changes the shown values only and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  await row(page, 'ai.tokens_per_month').getByLabel('New value').fill('750000');
  await page.getByLabel("Reason (kept in the platform's activity)").fill('x');
  await save(page).click();
  await expect(row(page, 'ai.tokens_per_month').locator('td').first()).toContainText('750000');
  expect(asked).toEqual([]);
});
