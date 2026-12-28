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
  item('tenant.languages', { type: 'text_list', value: ['en'], default: [], set: true, min: null, max: 1, options: ['en', 'fr'] }),
  item('automations.paused', { type: 'flow_set', value: ['reminder'], default: [], set: true, min: null, max: null }),
  item('modules.enabled', { type: 'module_set', value: [], default: [], min: null, max: null }),
  item('calendar.closed_days', { type: 'date_list', value: [], default: [], min: null, max: null }),
  item('person.import_columns', { type: 'text_list', value: ['last_name', 'first_name', 'email'], default: [], set: true, min: null, max: null, options: ['email', 'first_name', 'last_name', 'phone'] }),
  item('access.role_order', { type: 'text_list', value: ['tutor', 'manager'], default: [], set: true, min: null, max: null }),
  item('access.hidden_types', { type: 'text_list', value: ['coordinator:1111'], default: [], set: true, min: null, max: null, options: ['coordinator'] }),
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
const listedOf = (b: { values: Record<string, unknown> }, k: string) => (Array.isArray(b.values[k]) ? (b.values[k] as string[]) : []);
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
  await expect(row(page, 'calendar.closed_days')).toContainText('This page cannot change this kind of value yet');
  await expect(row(page, 'tenant.languages').locator('td').nth(2)).toHaveText('At most 1');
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

const reason = (page: Page) => page.getByLabel("Reason (kept in the platform's activity)");
const patches = (asks: Ask[]) => asks.filter((a) => a.method === 'PATCH').map((a) => a.body);

test('a list is changed entry by entry: one taken out, one added, sent whole; back as it was is no change', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  const r = row(page, 'messaging.inbox_channels');
  await r.getByRole('button', { name: 'Take in_app out' }).click();
  await reason(page).fill('Email only');
  await expect(save(page), 'limits: a list changed counts as a change').toHaveText('Save 1 changes');
  await r.getByLabel('Entry to add').fill('in_app');
  await r.getByRole('button', { name: 'Add' }).click();
  await expect(save(page), 'limits: the same list again is no change').toBeDisabled();
  await r.getByLabel('Entry to add').fill('email');
  await r.getByLabel('Entry to add').press('Enter');
  await save(page).click();
  await expect(r.locator('td').first()).toHaveText('in_app, emailSet for the platform');
  await expect(save(page)).toHaveText('Save 0 changes');
  await expect(r, 'limits: a saved list is no longer a change').not.toContainText('Someone changed this list');
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'messaging.inbox_channels': ['in_app', 'email'] }, reason: 'Email only' }]);
});

test('an automation is switched off by its id, and one the packs do not have is refused in words', async ({ page }) => {
  const asks = await serve(page, 'platform_admin', (b) => (listedOf(b, 'automations.paused').includes('nightly_typo') ? { status: 422, json: { code: 'config.unknown_flow', params: { key: 'automations.paused', value: 'nightly_typo' }, status: 422 } } : { status: 200, json: { version: 4, items: DOC.items } }));
  await open(page, LIVE, at, 1280);
  const r = row(page, 'automations.paused');
  await expect(r).toContainText('Type the id as its pack declares it');
  await r.getByLabel('Automation to add, by its id').fill('nightly_typo');
  await r.getByRole('button', { name: 'Add' }).click();
  await reason(page).fill('Stop it during the move');
  await save(page).click();
  await expect(page.getByRole('alert'), 'limits: an automation the packs lack is refused in words').toHaveText('nightly_typo is not an automation of the loaded packs (automations.paused).');
  await r.getByRole('button', { name: 'Take nightly_typo out' }).click();
  await r.getByLabel('Automation to add, by its id').fill('nightly_digest');
  await r.getByRole('button', { name: 'Add' }).click();
  await save(page).click();
  await expect(page.getByRole('alert')).toHaveCount(0);
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks).map((b) => (b as { values: object }).values)).toEqual([{ 'automations.paused': ['reminder', 'nightly_typo'] }, { 'automations.paused': ['reminder', 'nightly_digest'] }]);
});

test('a module the list needs is named when the set is refused', async ({ page }) => {
  await serve(page, 'platform_admin', () => ({ status: 422, json: { code: 'module.missing_dependency', params: { module: 'matching', needs: 'occurrences' }, status: 422 } }));
  await open(page, LIVE, at, 1280);
  await expect(row(page, 'modules.enabled'), 'limits: the module set says a pack of its own keeps its modules').toContainText('A pack that sets its own modules keeps them for its agencies');
  await row(page, 'modules.enabled').getByLabel('Module to add, by its id').fill('matching');
  await row(page, 'modules.enabled').getByRole('button', { name: 'Add' }).click();
  await reason(page).fill('x');
  await save(page).click();
  await expect(page.getByRole('alert')).toHaveText('The module matching needs occurrences, which is not in the list.');
});

test('served choices are boxes to tick, no more than the most allowed; a set list can go back to its default', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  const r = row(page, 'tenant.languages');
  await expect(r.getByRole('checkbox', { name: 'en' })).toBeChecked();
  await expect(r.getByRole('checkbox', { name: 'fr' }), 'limits: no more choices ticked than the most allowed').toBeDisabled();
  await r.getByRole('checkbox', { name: 'en' }).uncheck();
  await r.getByRole('checkbox', { name: 'fr' }).check();
  await row(page, 'automations.paused').getByRole('checkbox', { name: 'Go back to the default' }).check();
  await expect(row(page, 'automations.paused').getByLabel('Automation to add, by its id')).toHaveCount(0);
  await reason(page).fill('French only');
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'automations.paused': null, 'tenant.languages': ['fr'] }, reason: 'French only' }]);
});

test('a text list keeps its order: an entry moved up is a change, sent in the new order', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  const r = row(page, 'access.role_order');
  await expect(r.getByRole('button', { name: 'Move tutor up one' })).toHaveCount(0);
  await r.getByRole('button', { name: 'Move manager up one' }).click();
  await reason(page).fill('Managers rank first');
  await expect(save(page), 'limits: a text list in another order is a change').toHaveText('Save 1 changes');
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'access.role_order': ['manager', 'tutor'] }, reason: 'Managers rank first' }]);
});

test('a box ticked again goes back where it stood; a new one goes last, and the row says the order sent', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  const r = row(page, 'person.import_columns');
  await r.getByRole('checkbox', { name: 'last_name' }).uncheck();
  await r.getByRole('checkbox', { name: 'last_name' }).check();
  await reason(page).fill('Phone too');
  await expect(save(page), 'limits: a box ticked again keeps its place').toHaveText('Save 0 changes');
  await r.getByRole('checkbox', { name: 'phone' }).check();
  await expect(r).toContainText('Sent in this order: last_name, first_name, email, phone');
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'person.import_columns': ['last_name', 'first_name', 'email', 'phone'] }, reason: 'Phone too' }]);
});

test('a value outside the served choices keeps the entry editor, and the choices are only offered as hints', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  const r = row(page, 'access.hidden_types');
  await expect(r.getByRole('checkbox', { name: 'coordinator' }), 'limits: a value outside the choices keeps the entry editor').toHaveCount(0);
  await r.getByRole('button', { name: 'Take coordinator:1111 out' }).click();
  await r.getByLabel('Entry to add').fill('coordinator:2222');
  await r.getByRole('button', { name: 'Add' }).click();
  await reason(page).fill('Another one hidden');
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'access.hidden_types': ['coordinator:2222'] }, reason: 'Another one hidden' }]);
});

test('an id typed and not added holds the save back, and says so', async ({ page }) => {
  const asks = await serve(page, 'platform_admin');
  await open(page, LIVE, at, 1280);
  await row(page, 'automations.paused').getByLabel('Automation to add, by its id').fill('nightly_digest');
  await row(page, 'identity.self_signup').getByLabel('New value').selectOption('true');
  await reason(page).fill('pause it');
  await expect(row(page, 'automations.paused')).toContainText('Add what is typed, or clear it, before saving.');
  await expect(save(page), 'limits: what is typed and not added holds the save').toBeDisabled();
  await row(page, 'automations.paused').getByRole('button', { name: 'Add' }).click();
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks)).toEqual([{ version: 3, values: { 'identity.self_signup': true, 'automations.paused': ['reminder', 'nightly_digest'] }, reason: 'pause it' }]);
});

test('a list someone else changed meanwhile is read again, and the change made on the old one is not sent over it', async ({ page }) => {
  const newer = { version: 4, items: DOC.items.map((x) => (x.key === 'automations.paused' ? { ...x, value: ['theirs_incident'] } : x)) };
  const asks: Ask[] = [];
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: team('platform_admin') }));
  await page.route('**/v1/platform/values', async (r) => {
    const q = r.request();
    asks.push({ method: q.method(), body: q.postDataJSON() });
    if (q.method() === 'GET') return r.fulfill({ json: asks.filter((a) => a.method === 'GET').length > 1 ? newer : DOC });
    if ((q.postDataJSON() as { version: number }).version === 3) return r.fulfill({ status: 409, json: { code: 'record.stale', params: {}, status: 409 } });
    return r.fulfill({ json: { ...newer, version: 5 } });
  });
  await open(page, LIVE, at, 1280);
  const r = row(page, 'automations.paused');
  await r.getByLabel('Automation to add, by its id').fill('mine');
  await r.getByRole('button', { name: 'Add' }).click();
  await reason(page).fill('Pause mine');
  await save(page).click();
  await page.getByRole('button', { name: 'Read them again' }).click();
  await expect(r.locator('td').first()).toHaveText('theirs_incidentSet for the platform');
  await expect(r).toContainText('Someone changed this list since: your change to it was dropped.');
  await expect(save(page), 'limits: a list changed by someone else is not sent over').toBeDisabled();
  await r.getByLabel('Automation to add, by its id').fill('mine');
  await r.getByRole('button', { name: 'Add' }).click();
  await save(page).click();
  // the PATCH reaches the test's server after the click returns
  await expect.poll(() => patches(asks).at(-1)).toEqual({ version: 4, values: { 'automations.paused': ['theirs_incident', 'mine'] }, reason: 'Pause mine' });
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
  await row(page, 'automations.paused').getByLabel('Automation to add, by its id').fill('reminder');
  await row(page, 'automations.paused').getByRole('button', { name: 'Add' }).click();
  await page.getByLabel("Reason (kept in the platform's activity)").fill('x');
  await save(page).click();
  await expect(row(page, 'automations.paused').locator('td').first()).toHaveText('reminderSet for the platform');
  expect(asked).toEqual([]);
});
