// The agency's Connections page: a provider per kind (GET /v1/settings/connections, PUT .../{kind}) and the keys (GET
// /v1/settings/secrets, PUT and DELETE .../{name}), with the token and X-Tenant; mocked endpoints, then the fixtures.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const at = `#/agency/${T1}/connections`;
const kind = (k: string, over: object = {}) => ({ kind: k, label: k === 'sms' ? 'Text messages' : 'Email', recipients: true, providers: [],
  provider: null, state: null, version: null, settings: {}, last_failure: null, changed_by: null, changed_at: null, ...over });
const SMS = kind('sms', { providers: ['sms-a', 'sms-b'], provider: 'sms-a', state: 'on', version: 3, settings: { sender: 'Agency' }, changed_at: '2026-12-22T09:30:00Z' });
const KEYS = { items: [{ name: 'sms.api_key', label: 'Key of the text message provider', set: true, version: 1, set_by: 'u-1', set_at: '2026-12-22T09:31:00Z' }] };
type Ask = { method: string; path: string; body: unknown; auth?: string; tenant?: string };

/** Both lists, and each change answering `answer`. */
async function serve(page: Page, answer: (a: Ask) => { status: number; json?: unknown } = (a) => ({ status: a.method === 'DELETE' ? 204 : 200, json: a.method === 'PUT' && a.path.includes('/connections/') ? { ...SMS, ...(a.body as object), state: 'testing' } : {} })) {
  const asks: Ask[] = [];
  await page.route(/\/v1\/settings\/(connections|secrets)/, async (r) => {
    const q = r.request();
    const a: Ask = { method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON(), auth: q.headers().authorization, tenant: q.headers()['x-tenant'] };
    asks.push(a);
    if (a.method === 'GET') return r.fulfill({ json: a.path.endsWith('secrets') ? KEYS : { items: [kind('email'), SMS] } });
    const x = answer(a);
    await r.fulfill(x.status === 204 ? { status: 204 } : { status: x.status, json: x.json });
  });
  return asks;
}
const row = (page: Page, k: string) => page.locator(`tr[data-kind="${k}"]`);
const key = (page: Page) => page.locator('li[data-key="sms.api_key"]');

test('each kind with its provider and state, and each key set or not, never its value: with the token and X-Tenant', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'sms')).toContainText('sms-a');
  await expect(row(page, 'sms').locator('.chip')).toHaveText('On');
  await expect(row(page, 'sms')).toContainText('Changed Dec 22, 2026');
  await expect(row(page, 'email')).toContainText('None chosen');
  await expect(row(page, 'email')).toContainText('No provider on offer yet');
  await expect(key(page)).toContainText('Key of the text message provider');
  await expect(key(page).locator('.chip')).toHaveText('Set Dec 22, 2026');
  const both = [['GET', '/v1/settings/connections', 'Bearer test-token', T1], ['GET', '/v1/settings/secrets', 'Bearer test-token', T1]];
  expect(asks.map((a) => [a.method, a.path, a.auth, a.tenant])).toEqual(expect.arrayContaining(both));
});

test("another provider: it says the old one's keys go, sends no settings, and reads both lists again", async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  await expect(row(page, 'sms')).toContainText('Its keys are deleted: those of sms-a serve it only.');
  await row(page, 'sms').getByRole('button', { name: 'Use it' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'GET').length).toBe(4);
  expect(asks.filter((a) => a.method === 'PUT')).toEqual([{ method: 'PUT', path: '/v1/settings/connections/sms', body: { provider: 'sms-b', settings: {} }, auth: 'Bearer test-token', tenant: T1 }]);
});

test('turning it off keeps its provider and settings', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'PUT').map((a) => a.body)).toEqual([{ provider: 'sms-a', settings: { sender: 'Agency' }, off: true }]);
});

test('a key is sent once, the field is emptied, and its value is nowhere on the page; it can be removed', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await key(page).getByLabel('Replace it with').fill('s3cret-value');
  await key(page).getByRole('button', { name: 'Save the key' }).click();
  await expect(key(page).getByLabel('Replace it with')).toHaveValue('');
  expect(await page.content()).not.toContain('s3cret-value');
  await key(page).getByRole('button', { name: 'Remove' }).click();
  await expect.poll(() => asks.filter((a) => a.method !== 'GET').map((a) => [a.method, a.path, a.body, a.auth, a.tenant])).toEqual([
    ['PUT', '/v1/settings/secrets/sms.api_key', { value: 's3cret-value' }, 'Bearer test-token', T1],
    ['DELETE', '/v1/settings/secrets/sms.api_key', null, 'Bearer test-token', T1],
  ]);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a refusal says why in words where it can, and changes nothing shown', async ({ page }) => {
  await serve(page, (a) => (a.path.includes('/secrets/') ? { status: 403, json: { code: 'access.denied', params: {}, status: 403 } } : { status: 422, json: { code: 'connection.missing_setting', params: { setting: 'sender' }, status: 422 } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  await row(page, 'sms').getByRole('button', { name: 'Use it' }).click();
  await expect(row(page, 'sms').getByRole('alert')).toHaveText('This provider needs settings this page cannot set yet.');
  await expect(row(page, 'sms')).toContainText('sms-a');
  await key(page).getByLabel('Replace it with').fill('refused-key-value');
  await key(page).getByRole('button', { name: 'Save the key' }).click();
  await expect(key(page).getByRole('alert')).toHaveText("Your role can't change this.");
  await expect(key(page).getByLabel('Replace it with')).toHaveValue(''); // refused, the key is still not kept
  expect(await page.content()).not.toContain('refused-key-value');
});

test('a key typed for one agency is gone on the next: the field is empty there and nothing sends it', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await key(page).getByLabel('Replace it with').fill('KEY-OF-A');
  await page.evaluate((h) => (location.hash = h), at.replace(T1, T2));
  await expect.poll(() => asks.filter((a) => a.tenant === T2).length).toBe(2);
  await expect(key(page).getByLabel('Replace it with')).toHaveValue('');
  await expect(key(page).getByRole('button', { name: 'Save the key' })).toBeDisabled();
  expect(await page.content()).not.toContain('KEY-OF-A');
  expect(asks.filter((a) => a.method !== 'GET')).toEqual([]);
});

test("an answer for the last agency, coming after the switch, shows nothing on the next one's page", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  const asks = await serve(page);
  // the last agency's change is held, then answers yes: it must not make the next agency's page read again
  await page.route(/\/v1\/settings\/connections\/sms$/, async (r) => (await held, r.fulfill({ json: { ...SMS, state: 'off' } })));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await page.evaluate((h) => (location.hash = h), at.replace(T1, T2));
  await expect.poll(() => asks.filter((a) => a.tenant === T2).length).toBe(2);
  release();
  await page.waitForTimeout(300);
  await expect(page.getByRole('alert')).toHaveCount(0);
  expect(asks.filter((a) => a.tenant === T2 && a.method === 'GET')).toHaveLength(2);
});

test('the fixtures build changes the shown rows only and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 1280);
  await expect(row(page, 'ai')).toContainText('ai-simulator');
  await row(page, 'ai').getByRole('button', { name: 'Turn off' }).click();
  await expect(row(page, 'ai').locator('.chip')).toHaveText('Off');
  await page.locator('li[data-key="inbound.simulator_secret"]').getByLabel('Enter the key').fill('x');
  await page.locator('li[data-key="inbound.simulator_secret"]').getByRole('button', { name: 'Save the key' }).click();
  await expect(page.locator('li[data-key="inbound.simulator_secret"] .chip')).toHaveText('Set');
  expect(asked).toEqual([]);
});
