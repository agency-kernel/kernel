import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

// Changes & publish publishes the screen document's draft too (Look & words, POST /v1/screen-overlays/publish), with
// the same reason, after the settings. The fixture's draft hides one column of the learners' list: one change.
const T1 = '00000000-0000-4000-8000-00000000a001';
const at = `#/agency/${T1}/publish`;
const OVERLAYS = JSON.parse(readFileSync(new URL('../../console/src/screens/fixtures/screen-overlays.json', import.meta.url), 'utf8'));
const card = (page: Page) => page.locator('.screens-draft');
const reason = (page: Page) => page.getByRole('textbox', { name: /^Reason/ });
const seed = (page: Page, draft: Record<string, unknown>) =>
  page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), draft);

test('the screen draft goes with the settings: one reason, both live', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at, 1280);
  await expect(card(page)).toHaveText('Screens and words · 1 change not live yet, published with the settingsLeave out');
  await expect(card(page).getByRole('link', { name: 'Screens and words' })).toHaveAttribute('href', `#/agency/${T1}/screens`);
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await expect(page.getByRole('status')).toContainText('Version 8 is live. People see it on their next page load. Screens and words are live too.');
  await expect(card(page)).toHaveText('Screens and words · 0 changes not live yet, published with the settings');
});

test('the screen draft alone publishes; left out, there is nothing to publish', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await card(page).getByRole('button', { name: 'Leave out Screens and words' }).click();
  await expect(card(page).locator('.left-out')).toHaveText('Left out of this publish, kept for later. Put back');
  await reason(page).fill('Shorter list');
  await expect(page.getByRole('button', { name: 'Publish version 8' }), 'A PUBLISH OF NOTHING').toBeDisabled();
  await card(page).getByRole('button', { name: 'Put back' }).click();
  await page.getByRole('button', { name: 'Publish screens and words' }).click();
  await expect(page.getByRole('status')).toHaveText('Screens and words are live.');
  // no settings version was made
  await expect(page.locator('.history [data-version="8"]')).toHaveCount(0);
});

test('a scheduled publish leaves the screen draft out, and says so', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at, 1280);
  await page.getByRole('radio', { name: 'At a set time' }).check();
  await expect(card(page).getByRole('note')).toHaveText('Not part of a scheduled publish: screens and words go live when published now.');
  await page.getByLabel(/^Publish at/).fill('2027-01-04T08:00');
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await expect(page.getByRole('status')).not.toContainText('Screens and words');
  await expect(card(page)).toContainText('1 change not live yet');
});

async function serve(page: Page, publish: { status: number; json: unknown }, overlays: { status: number; json: unknown } = { status: 200, json: OVERLAYS }) {
  const asked: { method: string; path: string; tenant?: string; body?: unknown }[] = [];
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 7, items: [] } }));
  await page.route('**/v1/screen-overlays**', (r) => {
    const q = r.request();
    asked.push({ method: q.method(), path: new URL(q.url()).pathname, tenant: q.headers()['x-tenant'], body: q.postDataJSON() ?? undefined });
    return r.fulfill(q.method() === 'POST' ? publish : overlays);
  });
  return asked;
}

test('product build: POST /v1/screen-overlays/publish at the version read, with the reason; a slow filter is said', async ({ page }) => {
  const live = { ...OVERLAYS, live: OVERLAYS.draft, version: 4, slow_filters: ['filters.0.items.0'] };
  const asked = await serve(page, { status: 200, json: live });
  await open(page, LIVE, at, 1280);
  await expect(card(page)).toContainText('1 change not live yet');
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish screens and words' }).click();
  await expect(page.getByRole('status')).toHaveText('Screens and words are live. These filters are slow on your data: filters.0.items.0.');
  expect(asked.filter((a) => a.method === 'POST')).toEqual([{ method: 'POST', path: '/v1/screen-overlays/publish', tenant: T1, body: { version: 3, reason: 'Shorter list' } }]);
  // the answer is the documents after the publish: nothing left to publish
  await expect(card(page)).toContainText('0 changes not live yet');
});

test('product build: a refusal names each place, the draft is read again and the reason kept', async ({ page }) => {
  const errors = [{ code: 'ui.overlay.filter_op', params: { path: 'filters.0.items.2' } }, { code: 'ui.overlay.unknown_field', params: { path: 'filters.1.items.0' } }];
  const asked = await serve(page, { status: 422, json: { code: 'ui.overlay.filter_op', params: { path: 'filters.0.items.2' }, status: 422, errors } });
  await open(page, LIVE, at, 1280);
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish screens and words' }).click();
  await expect(page.locator('[data-state="publish-failed"]')).toHaveText('Screens and words were not published: filters.0.items.2: ui.overlay.filter_op, filters.1.items.0: ui.overlay.unknown_field');
  await expect(reason(page)).toHaveValue('Shorter list');
  await expect.poll(() => asked.filter((a) => a.method === 'GET').length, 'NOT READ AGAIN').toBe(2);
  await expect(page.getByRole('status')).toHaveCount(0);
});

test('product build: a screen draft that cannot be read is said, never counted, and not published', async ({ page }) => {
  const asked = await serve(page, { status: 200, json: OVERLAYS }, { status: 500, json: { code: 'internal' } });
  await open(page, LIVE, at, 1280);
  await expect(card(page)).toHaveText('Screens and words · could not be read (internal): not published from here');
  await reason(page).fill('Shorter list');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
  expect(asked.filter((a) => a.method === 'POST')).toEqual([]);
});

test('product build: the settings publish first; a screen refusal after them says the settings are live', async ({ page }) => {
  const order: string[] = [];
  const week = { key: 'tenant.week_starts_on', type: 'enum', label: 'First day of the week', secret: false, value: 'monday', source: 'tenant', default: 'monday', levels: { platform: null, pack: 'monday', targeted: [], tenant: 'monday' }, ceiling: null, min: null, max: null, options: ['monday', 'sunday'], can_edit: true };
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: { version: 7, items: [week] } }));
  await page.route('**/v1/settings/draft**', (r) => {
    const m = r.request().method();
    if (m === 'GET') return r.fulfill({ json: { draft: { base_version: 7, changes: order.length ? {} : { 'tenant.week_starts_on': 'sunday' } }, version: order.length ? 8 : 7 } });
    order.push(`${m} ${new URL(r.request().url()).pathname}`);
    return r.fulfill({ json: { version: 8 } });
  });
  await serve(page, { status: 409, json: { code: 'record.stale', status: 409, errors: [] } });
  await page.route('**/v1/screen-overlays/publish', (r) => (order.push('POST /v1/screen-overlays/publish'), r.fulfill({ status: 409, json: { code: 'record.stale', status: 409, errors: [] } })));
  await open(page, LIVE, at, 1280);
  await expect(page.locator('tr[data-key="tenant.week_starts_on"]')).toBeVisible();
  await reason(page).fill('Week and list');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await expect(page.locator('[data-state="publish-failed"]')).toHaveText('The settings are live, but screens and words were not published: Someone published other changes meanwhile: the page now shows what is live. Make your change again.');
  await expect(page.getByRole('status')).toContainText('Version 8 is live.');
  expect(order, 'SCREENS BEFORE SETTINGS').toEqual(['PUT /v1/settings/draft', 'POST /v1/settings/draft/publish', 'POST /v1/screen-overlays/publish']);
});

test('product build: a draft read for the agency left is never shown, nor published, under the one opened', async ({ page }) => {
  const posts: unknown[] = [];
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 7, items: [] } }));
  await page.route('**/v1/screen-overlays**', async (r) => {
    if (r.request().method() === 'POST') return posts.push(r.request().headers()['x-tenant']), r.fulfill({ json: OVERLAYS });
    // the first agency's answer comes late, after the second one's
    if (r.request().headers()['x-tenant'] === T1) return new Promise<void>((done) => setTimeout(() => done(r.fulfill({ json: OVERLAYS })), 1500));
    return r.fulfill({ json: { ...OVERLAYS, draft: OVERLAYS.live } });
  });
  await open(page, LIVE, at, 1280);
  await page.evaluate(() => (location.hash = '#/agency/b-2/publish'));
  await expect(card(page)).toContainText('0 changes not live yet');
  await page.waitForTimeout(2000);
  await expect(card(page), 'THE AGENCY LEFT SHOWS HERE').toContainText('0 changes not live yet');
  await reason(page).fill('Shorter list');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
  expect(posts).toEqual([]);
});

test('product build: a publish that works clears the refusal of the one before', async ({ page }) => {
  let n = 0;
  await serve(page, { status: 200, json: {} });
  await page.route('**/v1/screen-overlays/publish', (r) =>
    ++n === 1 ? r.fulfill({ status: 422, json: { code: 'ui.overlay.filter_field', errors: [{ code: 'ui.overlay.filter_field', params: { path: 'filters.0.items.0' } }] } }) : r.fulfill({ json: { ...OVERLAYS, live: OVERLAYS.draft, version: 4, slow_filters: [] } }),
  );
  await open(page, LIVE, at, 1280);
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish screens and words' }).click();
  await expect(page.locator('[data-state="publish-failed"]')).toBeVisible();
  await page.getByRole('button', { name: 'Publish screens and words' }).click();
  await expect(page.getByRole('status')).toHaveText('Screens and words are live.');
  await expect(page.locator('[data-state="publish-failed"]'), 'A REFUSAL BESIDE A PUBLISH THAT WORKED').toHaveCount(0);
});

test('product build: a second click while the screens publish sends nothing more', async ({ page }) => {
  let posts = 0;
  await serve(page, { status: 200, json: {} });
  await page.route('**/v1/screen-overlays/publish', async (r) => {
    posts += 1;
    await new Promise((done) => setTimeout(done, 800));
    return r.fulfill({ json: { ...OVERLAYS, live: OVERLAYS.draft, version: 4, slow_filters: [] } });
  });
  await open(page, LIVE, at, 1280);
  await reason(page).fill('Shorter list');
  await page.getByRole('button', { name: 'Publish screens and words' }).dblclick();
  await expect(page.getByRole('status')).toHaveText('Screens and words are live.');
  expect(posts, 'SENT TWICE').toBe(1);
});
