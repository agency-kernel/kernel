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
/** A provider's settings, on a card of its own. */
const formCard = (page: Page) => page.locator('[data-section="provider-form"]');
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
  await expect(formCard(page)).toContainText('Its keys are deleted: those of sms-a serve it only.');
  await formCard(page).getByRole('button', { name: 'Use it' }).click();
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

test('why: sent once as `reason` with the next change of a provider or a key, a removal included, then emptied', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  const why = page.getByLabel('Why you make the next change (optional). Do not mention anyone.');
  await expect(page.locator('[data-section="reason"]')).toContainText('everyone who reads the activity log sees these words');
  await why.fill('  New contract with sms-b ');
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect(why, 'THE REASON STAYS FOR A LATER CHANGE').toHaveValue('');
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'PUT').length).toBe(2);
  await why.fill('Key rotated');
  await key(page).getByLabel('Replace it with').fill('k-1');
  await key(page).getByRole('button', { name: 'Save the key' }).click();
  await expect(why).toHaveValue('');
  await why.fill('Provider gone');
  await key(page).getByRole('button', { name: 'Remove' }).click();
  await expect(why).toHaveValue('');
  // blank: sent as nothing, never as an empty reason
  await why.fill('   ');
  await key(page).getByRole('button', { name: 'Remove' }).click();
  await expect.poll(() => asks.filter((a) => a.method !== 'GET').length).toBe(5);
  expect(asks.filter((a) => a.method !== 'GET').map((a) => [a.method, a.path, a.body])).toEqual([
    ['PUT', '/v1/settings/connections/sms', { provider: 'sms-a', settings: { sender: 'Agency' }, off: true, reason: 'New contract with sms-b' }],
    ['PUT', '/v1/settings/connections/sms', { provider: 'sms-a', settings: { sender: 'Agency' }, off: true }],
    ['PUT', '/v1/settings/secrets/sms.api_key', { value: 'k-1', reason: 'Key rotated' }],
    ['DELETE', '/v1/settings/secrets/sms.api_key', { reason: 'Provider gone' }],
    ['DELETE', '/v1/settings/secrets/sms.api_key', null],
  ]);
});

test('why: a test or a cleared failure sends no reason and keeps it for the change after', async ({ page }) => {
  const failing = { ...SMS, last_failure: 'provider.rejected' };
  const asks: Ask[] = [];
  await page.route(/\/v1\/settings\/(connections|secrets)/, async (r) => {
    const q = r.request();
    const a: Ask = { method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON() };
    asks.push(a);
    if (a.method === 'GET') return r.fulfill({ json: a.path.endsWith('secrets') ? KEYS : { items: [kind('email'), failing] } });
    if (a.path.endsWith('/test')) return r.fulfill({ json: { failure: null } });
    return r.fulfill({ json: a.path.endsWith('/clear-failure') ? failing : { ...failing, ...(a.body as object) } });
  });
  await open(page, LIVE, at, 1280);
  const why = page.getByLabel('Why you make the next change (optional). Do not mention anyone.');
  await why.fill('Contract ended');
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').locator('[data-tested]')).toBeVisible();
  await row(page, 'sms').getByRole('button', { name: 'Clear the failure' }).click();
  await expect.poll(() => asks.filter((a) => a.path.endsWith('/clear-failure')).length).toBe(1);
  await expect(why, 'A TEST OR A CLEARED FAILURE EMPTIES THE REASON').toHaveValue('Contract ended');
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect(why).toHaveValue('');
  expect(asks.filter((a) => a.method === 'PUT').map((a) => (a.body as { reason?: string }).reason)).toEqual(['Contract ended']);
});

test('why: words typed while a change is on its way wait for the next change', async ({ page }) => {
  const asks = await serve(page);
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route(/\/v1\/settings\/connections\/sms$/, async (r) => {
    asks.push({ method: 'PUT', path: '/v1/settings/connections/sms', body: r.request().postDataJSON() });
    await held;
    await r.fulfill({ json: { ...SMS, state: 'off' } });
  });
  await open(page, LIVE, at, 1280);
  const why = page.getByLabel('Why you make the next change (optional). Do not mention anyone.');
  await why.fill('Contract ended');
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'PUT').length).toBe(1);
  await why.fill('Second reason');
  release();
  await expect(key(page).getByRole('button', { name: 'Remove' })).toBeEnabled();
  await expect(why, 'WORDS TYPED MEANWHILE ARE ERASED').toHaveValue('Second reason');
  await key(page).getByRole('button', { name: 'Remove' }).click();
  await expect(why).toHaveValue('');
  expect(asks.filter((a) => a.method !== 'GET').map((a) => (a.body as { reason?: string } | null)?.reason)).toEqual(['Contract ended', 'Second reason']);
});

test('why: a refused change keeps it, to send again', async ({ page }) => {
  const asks = await serve(page, () => ({ status: 409, json: { code: 'version.conflict' } }));
  await open(page, LIVE, at, 1280);
  const why = page.getByLabel('Why you make the next change (optional). Do not mention anyone.');
  await why.fill('New contract');
  await row(page, 'sms').getByRole('button', { name: 'Turn off' }).click();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(why).toHaveValue('New contract');
  expect(asks.filter((a) => a.method === 'PUT').map((a) => (a.body as { reason?: string }).reason)).toEqual(['New contract']);
});

test('a refusal says why in words where it can, and changes nothing shown', async ({ page }) => {
  await serve(page, (a) => (a.path.includes('/secrets/') ? { status: 403, json: { code: 'access.denied', params: {}, status: 403 } } : { status: 422, json: { code: 'connection.missing_setting', params: { setting: 'sender' }, status: 422 } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  await formCard(page).getByRole('button', { name: 'Use it' }).click();
  await expect(formCard(page).getByRole('alert')).toHaveText('Fill in every setting this provider asks for.');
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

// c-console-connections: test a connection, clear its failure, and its newest messages (POST .../{kind}/test and
// .../clear-failure, GET .../{kind}/deliveries)
const FAILING = { ...SMS, state: 'failing', last_failure: 'provider.refused' };
const LOG = { items: [
  { id: 'd1', entity: 'occurrence', record_id: 'r1', template: 'message.occurrence.reminder', state: 'sent', attempts: 1, reason: null, created_at: '2026-12-24T08:00:00Z', sent_at: '2026-12-24T08:00:05Z' },
  { id: 'd2', entity: 'occurrence', record_id: 'r2', template: 'message.x', state: 'dead', attempts: 3, reason: { code: 'provider.refused', params: {} }, created_at: '2026-12-23T17:10:00Z', sent_at: null },
], more: false };
/** The kinds (sms as `sms`), and each POST or the log answering `answer`. */
async function health(page: Page, sms: object, answer: (a: Ask) => { status: number; json?: unknown }) {
  const asks: Ask[] = [];
  await page.route(/\/v1\/settings\/(connections|secrets)/, async (r) => {
    const q = r.request();
    const a: Ask = { method: q.method(), path: new URL(q.url()).pathname, body: q.postDataJSON(), auth: q.headers().authorization, tenant: q.headers()['x-tenant'] };
    asks.push(a);
    if (a.method === 'GET' && !a.path.endsWith('/deliveries')) return r.fulfill({ json: a.path.endsWith('secrets') ? KEYS : { items: [kind('email'), sms] } });
    const x = answer(a);
    await r.fulfill({ status: x.status, json: x.json });
  });
  await page.route('**/v1/config/messages*', (r) => r.fulfill({ json: { templates: [{ key: 'message.occurrence.reminder', label: 'Session reminder' }] } }));
  return asks;
}

test('test it: the answer is said on the row, the list read again; a failed test names its code for support', async ({ page }) => {
  let failure: string | null = 'provider.refused';
  const asks = await health(page, SMS, () => ({ status: 200, json: { connection: SMS, failure } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').locator('[data-tested="failed"]')).toContainText('Tested just now: it did not pass.');
  await expect(row(page, 'sms').locator('[data-tested="failed"]')).toContainText('provider.refused');
  expect(asks.filter((a) => a.method === 'POST')).toEqual([{ method: 'POST', path: '/v1/settings/connections/sms/test', body: {}, auth: 'Bearer test-token', tenant: T1 }]);
  // both lists read again after it
  await expect.poll(() => asks.filter((a) => a.method === 'GET' && a.path.endsWith('/connections')).length).toBe(2);
  failure = null;
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').locator('[data-tested="passed"]')).toHaveText('Tested just now: the provider accepts the account.');
  await expect(row(page, 'sms').locator('[data-tested="failed"]')).toHaveCount(0);
});

test('a failed test says in words what to correct, now and on the next visit', async ({ page }) => {
  const words = { en: 'The provider refuses the sender: correct it in the connection', fr: "Le fournisseur refuse l'expéditeur : corrigez-le dans la connexion" };
  const failing = { ...SMS, state: 'failing', last_failure: 'connection.sender_refused', last_failure_words: words };
  await health(page, failing, () => ({ status: 200, json: { connection: failing, failure: 'connection.sender_refused', failure_words: words } }));
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'sms').locator('[data-failure]'), 'A FAILURE IS SHOWN AS A CODE').toHaveText([words.en]);
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').locator('[data-tested="failed"] [data-failure]')).toHaveText(words.en);
});

test('a test with nobody to send to says who to name first', async ({ page }) => {
  await health(page, SMS, () => ({ status: 409, json: { code: 'connection.no_test_recipient' } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(page.getByText('Name who gets it first: the test recipients')).toBeVisible();
});

test('a test answer goes as soon as anything changes: another provider, a key, or a refused test', async ({ page }) => {
  let answer: (a: Ask) => { status: number; json?: unknown } = () => ({ status: 200, json: { connection: SMS, failure: null } });
  await health(page, SMS, (a) => answer(a));
  await open(page, LIVE, at, 1280);
  const passed = row(page, 'sms').locator('[data-tested]');
  const pass = async () => {
    answer = () => ({ status: 200, json: { connection: SMS, failure: null } });
    await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
    await expect(passed).toHaveText('Tested just now: the provider accepts the account.');
  };
  // another provider in its place
  await pass();
  answer = (a) => ({ status: 200, json: { ...SMS, ...(a.body as object), state: 'testing' } });
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  await formCard(page).getByRole('button', { name: 'Use it' }).click();
  await expect(passed).toHaveCount(0);
  // a key saved
  await pass();
  answer = () => ({ status: 200, json: {} });
  await key(page).getByLabel('Replace it with').fill('another-key');
  await key(page).getByRole('button', { name: 'Save the key' }).click();
  await expect(passed).toHaveCount(0);
  // a second test refused: the refusal alone
  await pass();
  answer = () => ({ status: 409, json: { code: 'connection.changed', params: {} } });
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').getByRole('alert')).toHaveText('Someone changed this connection meanwhile. Look again, then test it.');
  await expect(passed).toHaveCount(0);
});

test('the log of the kind asked for last is the one shown, whatever answers first', async ({ page }) => {
  const EMAIL = kind('email', { providers: ['email-a'], provider: 'email-a', state: 'on', version: 1 });
  let slow: () => void = () => {};
  const held = new Promise<void>((r) => (slow = r));
  await page.route(/\/v1\/settings\/(connections|secrets)/, async (r) => {
    const path = new URL(r.request().url()).pathname;
    if (path.endsWith('/sms/deliveries')) return (await held, r.fulfill({ json: LOG }));
    if (path.endsWith('/email/deliveries')) return r.fulfill({ json: { items: [{ ...LOG.items[0], id: 'e1', template: 'message.email.only' }], more: false } });
    return r.fulfill({ json: path.endsWith('secrets') ? KEYS : { items: [EMAIL, SMS] } });
  });
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  await row(page, 'email').getByRole('button', { name: 'Newest messages' }).click();
  const log = page.locator('[data-section="deliveries"]');
  await expect(log).toContainText('message.email.only');
  slow();
  await page.waitForTimeout(300);
  await expect(log.locator('h2')).toHaveText('Newest messages: Email');
  await expect(log).not.toContainText('Session reminder');
});

test('no test while off, nor without a provider; a refused test reads in words', async ({ page }) => {
  await health(page, { ...SMS, state: 'off' }, () => ({ status: 409, json: { code: 'connection.switched_off', params: {} } }));
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'sms').getByRole('button', { name: 'Turn back on' })).toBeVisible();
  await expect(row(page, 'sms').getByRole('button', { name: 'Test it' })).toHaveCount(0);
  await expect(row(page, 'email').getByRole('button', { name: 'Test it' })).toHaveCount(0);
  await page.unrouteAll();
  await page.goto('about:blank');
  await health(page, SMS, () => ({ status: 409, json: { code: 'connection.no_test', params: {} } }));
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'sms').getByRole('alert')).toHaveText('This provider cannot be tested from here.');
  await expect(row(page, 'sms').locator('[data-tested]')).toHaveCount(0);
});

test('clear the failure: only when there is one, sent for that kind with X-Tenant', async ({ page }) => {
  const asks = await health(page, FAILING, () => ({ status: 200, json: { ...FAILING, last_failure: null } }));
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'sms').getByRole('button', { name: 'Clear the failure' })).toBeVisible();
  await expect(row(page, 'email').getByRole('button', { name: 'Clear the failure' })).toHaveCount(0);
  await row(page, 'sms').getByRole('button', { name: 'Clear the failure' }).click();
  await expect.poll(() => asks.filter((a) => a.method === 'POST').map((a) => [a.path, a.tenant])).toEqual([['/v1/settings/connections/sms/clear-failure', T1]]);
});

test('the newest messages: what became of each, by its name, never to whom; a cut log says so', async ({ page }) => {
  let more = false;
  const asks = await health(page, SMS, () => ({ status: 200, json: { ...LOG, more } }));
  await open(page, LIVE, at, 1280);
  // no log for a kind with no provider
  await expect(row(page, 'sms').getByRole('button', { name: 'Newest messages' })).toBeVisible();
  await expect(row(page, 'email').getByRole('button', { name: 'Newest messages' })).toHaveCount(0);
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  const log = page.locator('[data-section="deliveries"]');
  await expect(log.locator('h2')).toHaveText('Newest messages: Text messages');
  const rows = log.locator('tbody tr');
  await expect(rows).toHaveCount(2);
  for (const [i, words] of [[0, ['Session reminder', 'Sent', 'Dec 24, 2026, 8:00 AM UTC']], [1, ['message.x', 'Not sent after 3 tries', 'provider.refused', 'Dec 23, 2026, 5:10 PM UTC']]] as const)
    for (const w of words) await expect(rows.nth(i)).toContainText(w);
  await expect(rows.nth(0)).not.toContainText('tries');
  expect(asks.filter((a) => a.path.endsWith('/deliveries')).map((a) => [a.path, a.tenant])).toEqual([['/v1/settings/connections/sms/deliveries', T1]]);
  await expect(log).not.toContainText('Only the newest');
  // closed, then opened on a cut log
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  await expect(log).toHaveCount(0);
  more = true;
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  await expect(log).toContainText('Only the newest 2 are shown.');
});

test('an empty log: none yet, or, when cut, none you can see; a refused log reads in words', async ({ page }) => {
  let answer: { status: number; json?: unknown } = { status: 200, json: { items: [], more: false } };
  await health(page, SMS, () => answer);
  await open(page, LIVE, at, 1280);
  const log = page.locator('[data-section="deliveries"]');
  const again = async () => {
    await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
    if ((await log.count()) === 0) await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  };
  await again();
  await expect(log).toContainText('No message has gone through it yet.');
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  answer = { status: 200, json: { items: [], more: true } };
  await again();
  await expect(log).toContainText('None of the newest messages is one you can see.');
  await row(page, 'sms').getByRole('button', { name: 'Newest messages' }).click();
  answer = { status: 403, json: { code: 'access.denied', params: {} } };
  await again();
  await expect(log.getByRole('alert')).toHaveText("Your role can't see this.");
});

test('fixtures build: the sample log and a test that passes', async ({ page }) => {
  // the sample list with a provider chosen for email, so its log can be opened
  const { readFileSync } = await import('node:fs');
  const list = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-connections.json', import.meta.url), 'utf8'));
  list.items = list.items.map((x: { kind: string }) => (x.kind === 'email' ? { ...x, provider: 'email-simulator', state: 'on' } : x));
  await page.route('**/assets/settings-connections-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(list)};` }));
  await open(page, FIXTURES, at, 1280);
  await row(page, 'email').getByRole('button', { name: 'Newest messages' }).click();
  await expect(page.locator('[data-section="deliveries"] tbody tr')).toHaveCount(3);
  // ai sends to nobody: it has a provider, and no log
  await expect(row(page, 'ai').getByRole('button', { name: 'Test it' })).toBeVisible();
  await expect(row(page, 'ai').getByRole('button', { name: 'Newest messages' })).toHaveCount(0);
  await expect(page.locator('[data-section="deliveries"] tr[data-state="dead"]')).toContainText('Not sent after 3 tries');
  await expect(row(page, 'ai').locator('.chip')).toHaveText('On');
  await row(page, 'ai').getByRole('button', { name: 'Test it' }).click();
  await expect(row(page, 'ai').locator('[data-tested="passed"]')).toBeVisible();
});

// k-channels-offer: a provider's settings, its confirmation and the messages it has no template for (`offers`, `confirm`
// and `templates` of GET /v1/settings/connections), drawn from what the provider declares
const asked = (setting: string, type: string, en: string, over: object = {}) => ({ setting, type, required: true, drops_keys: false, retest: false, texts: { en, fr: `${en} (fr)` }, ...over });
const ASKS = {
  offers: [
    { provider: 'sms-a', settings: [asked('host', 'host', 'Server', { drops_keys: true }), asked('sender', 'text', 'Sender')], keys: ['sms.api_key'] },
    { provider: 'sms-b', settings: [asked('port', 'int', 'Port'), asked('eu', 'bool', 'Data stays in the EU'), asked('note', 'text', 'Label', { required: false })], keys: ['sms.api_key'] },
  ],
  confirm: [{ provider: 'sms-b', setting: 'follows', texts: { en: 'It records who opens each message and who follows a link in it, and keeps everyone who gets one as a contact. We agree.', fr: 'Il note qui ouvre un message.' } }],
  templates: [{ provider: 'sms-b', key: 'sms.provider_templates', missing: [{ message: 'message.code', required: true }, { message: 'message.occurrence.reminder', required: false }] }],
};
const puts = (asks: Ask[]) => asks.filter((a) => a.method === 'PUT').map((a) => a.body);
const OK = (a: Ask) => ({ status: 200, json: { ...SMS, ...(a.body as object) } });

test('a new provider: its settings by type, its words to confirm in full, and nothing sent before both are there', async ({ page }) => {
  const asks = await health(page, { ...SMS, ...ASKS }, OK);
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  const form = page.locator('[data-form="sms-b"]');
  const use = form.getByRole('button', { name: 'Use it' });
  // read whole on a phone too: nothing of them runs past the window
  await page.setViewportSize({ width: 390, height: 900 });
  const box = await form.locator('[data-confirm="follows"]').boundingBox();
  expect(box!.x + box!.width, 'THE WORDS TO CONFIRM ARE CUT ON A PHONE').toBeLessThanOrEqual(390);
  await expect(form.locator('[data-confirm="follows"]')).toContainText('It records who opens each message and who follows a link in it, and keeps everyone who gets one as a contact. We agree.');
  await expect(form.locator('[data-needs-keys]')).toHaveText('Then enter below: Key of the text message provider.');
  await expect(form.locator('[data-templates] li')).toHaveText(['message.code (cannot be switched off)', 'Session reminder']);
  await form.getByLabel('Port').fill('587');
  await expect(use, 'A PROVIDER CAN BE USED BEFORE ITS WORDS ARE CONFIRMED').toBeDisabled();
  await form.locator('[data-confirm="follows"] input').check();
  await expect(use).toBeEnabled();
  await form.getByLabel('Port').fill('');
  await expect(use, 'A PROVIDER CAN BE USED WITHOUT A SETTING IT NEEDS').toBeDisabled();
  await form.getByLabel('Port').fill('587');
  await form.getByLabel('Data stays in the EU').check();
  await use.click();
  await expect.poll(() => puts(asks)).toEqual([{ provider: 'sms-b', settings: { port: 587, eu: true, follows: true } }]);
});

test('a box that is required and left as it is goes as a no, and one that is not required is not sent', async ({ page }) => {
  const [first, second] = ASKS.offers;
  const offers = [first, { ...second, settings: [...second.settings, asked('erase', 'bool', 'Erase for good', { required: false })] }];
  const asks = await health(page, { ...SMS, ...ASKS, offers }, OK);
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByLabel('Another provider').selectOption('sms-b');
  const form = page.locator('[data-form="sms-b"]');
  await expect(form.getByLabel('Data stays in the EU')).not.toBeChecked();
  await form.getByLabel('Port').fill('587');
  await form.locator('[data-confirm="follows"] input').check();
  await form.getByRole('button', { name: 'Use it' }).click();
  await expect.poll(() => puts(asks), 'A BOX LEFT AS IT IS IS NOT SENT').toEqual([{ provider: 'sms-b', settings: { port: 587, eu: false, follows: true } }]);
});

test("the settings of the provider in use: shown as they are, saved whole, and it says when a change deletes its keys", async ({ page }) => {
  const asks = await health(page, { ...SMS, ...ASKS, settings: { host: 'a.example.test', sender: 'Agency' } }, OK);
  await open(page, LIVE, at, 1280);
  await row(page, 'sms').getByRole('button', { name: 'Its settings' }).click();
  const form = page.locator('[data-form="sms-a"]');
  await expect(form.getByLabel('Server')).toHaveValue('a.example.test');
  await form.getByLabel('Sender').fill('Agency 2');
  await expect(form.locator('[data-needs-keys]')).toHaveCount(0);
  await form.getByLabel('Server').fill('b.example.test');
  await expect(form.locator('[data-needs-keys]'), 'THE KEYS GO AND THE PAGE DOES NOT SAY SO').toContainText('This deletes its keys');
  await form.getByRole('button', { name: 'Save its settings' }).click();
  await expect.poll(() => puts(asks)).toEqual([{ provider: 'sms-a', settings: { host: 'b.example.test', sender: 'Agency 2' } }]);
  await expect(form).toHaveCount(0);
});

test('a provider that gained its confirmation: off, saying why, and turned back on only after the yes', async ({ page }) => {
  let sms: object = { ...SMS, ...ASKS, provider: 'sms-b', state: 'off', settings: { port: 1 } };
  const asks: Ask[] = [];
  await page.route(/\/v1\/settings\/(connections|secrets)/, async (r) => {
    const a: Ask = { method: r.request().method(), path: new URL(r.request().url()).pathname, body: r.request().postDataJSON() };
    asks.push(a);
    if (a.method === 'PUT') sms = { ...sms, version: 4, settings: (a.body as { settings: object }).settings };
    await r.fulfill({ json: a.path.endsWith('secrets') ? KEYS : a.method === 'GET' ? { items: [kind('email'), sms] } : sms });
  });
  await open(page, LIVE, at, 1280);
  const on = row(page, 'sms').getByRole('button', { name: 'Turn back on' });
  await expect(row(page, 'sms').locator('[data-unconfirmed]')).toContainText('reads what this provider does');
  await expect(on, 'IT CAN BE TURNED ON BEFORE THE YES').toBeDisabled();
  await row(page, 'sms').getByRole('button', { name: 'Its settings' }).click();
  const form = page.locator('[data-form="sms-b"]');
  await form.locator('[data-confirm="follows"] input').check();
  await form.getByRole('button', { name: 'Save its settings' }).click();
  await expect(row(page, 'sms').locator('[data-unconfirmed]')).toHaveCount(0);
  await on.click();
  await expect.poll(() => puts(asks)).toEqual([
    { provider: 'sms-b', settings: { port: 1, eu: false, follows: true } },
    { provider: 'sms-b', settings: { port: 1, eu: false, follows: true }, off: false },
  ]);
});

test("a connection's field is the shared field: its height and its border are the field tokens", async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280);
  const field = page.locator('.connections .field').locator('input, select').first();
  await expect(field).toBeVisible();
  await page.locator('.layout').evaluate((e) => {
    for (const [k, v] of [['--field-height', '44px'], ['--field-border', 'rgb(1, 2, 3)']]) (e as HTMLElement).style.setProperty(k, v);
  });
  expect(await field.evaluate((e) => [getComputedStyle(e).minHeight, getComputedStyle(e).borderTopColor].join(' ')), "A CONNECTION'S FIELD READS THE FIELD TOKENS").toBe('44px rgb(1, 2, 3)');
});
