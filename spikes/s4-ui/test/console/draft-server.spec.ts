import { expect, test, type Page } from '@playwright/test';
import { LIVE, open } from './console.ts';

// The product build's draft is the server's (GET/PUT/DELETE /v1/settings/draft). The real walk is
// live/agency.spec.ts; this runs without a server, with the answers it gives (crates/server/src/settings_drafts.rs).
const EXPLAIN = { version: 3, items: [{ key: 'tenant.week_starts_on', type: 'enum', label: 'First day of the week', secret: false, value: 'monday', source: 'tenant', default: 'monday', levels: { platform: null, pack: 'monday', targeted: [], tenant: 'monday' }, ceiling: null, min: null, max: null, options: ['monday', 'sunday', 'saturday'], can_edit: true }] };

async function serve(page: Page, put: { status: number; json: unknown }) {
  const sent: unknown[] = [];
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: EXPLAIN }));
  await page.route('**/v1/settings/draft*', async (r) => {
    if (r.request().method() === 'GET') return r.fulfill({ json: { draft: { base_version: 3, changes: { 'tenant.week_starts_on': 'sunday' } }, version: 3 } });
    sent.push({ method: r.request().method(), body: r.request().postDataJSON() });
    return r.fulfill(put);
  });
  return sent;
}

test('product build: the draft shown is the server\'s, and a change is saved whole on the version it was based on', async ({ page }) => {
  const sent = await serve(page, { status: 200, json: {} });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  const week = page.locator('[data-key="tenant.week_starts_on"] select');
  await expect(week).toHaveValue('sunday');
  await expect(page.getByTestId('draft-counter')).toHaveAttribute('data-count', '1');
  await week.selectOption('saturday');
  await expect.poll(() => sent).toEqual([{ method: 'PUT', body: { base_version: 3, changes: { 'tenant.week_starts_on': 'saturday' } } }]);
  // the last change taken out: the server keeps no empty draft, so it is discarded
  await week.selectOption('monday');
  await expect.poll(() => sent.length).toBe(2);
  expect(sent[1]).toEqual({ method: 'DELETE', body: null });
});

test('product build: a save refused as out of date says so in plain words, and editing goes on', async ({ page }) => {
  await serve(page, { status: 409, json: { code: 'record.stale', params: { current: 4, entity: 'settings', expected: 3 }, status: 409 } });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await page.locator('[data-key="tenant.week_starts_on"] select').selectOption('saturday');
  await expect(page.locator('[data-state="read-only"]')).toHaveText(
    "Changes can't be saved here: Someone published other changes meanwhile: the page now shows what is live. Make your change again.",
  );
  await expect(page.locator('[data-key="tenant.week_starts_on"] select')).toBeEnabled();
});

test('product build: any other refused save names the server\'s code', async ({ page }) => {
  await serve(page, { status: 422, json: { code: 'config.out_of_range', params: {}, status: 422 } });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await page.locator('[data-key="tenant.week_starts_on"] select').selectOption('saturday');
  await expect(page.locator('[data-state="read-only"]')).toHaveText("Changes can't be saved here: the server refused it (config.out_of_range).");
});

test('product build: a draft based on an older version is saved on the version the server holds', async ({ page }) => {
  const sent: unknown[] = [];
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: EXPLAIN }));
  await page.route('**/v1/settings/draft*', (r) =>
    r.request().method() === 'GET'
      ? r.fulfill({ json: { draft: { base_version: 3, changes: { 'tenant.week_starts_on': 'sunday' } }, version: 4 } })
      : (sent.push(r.request().postDataJSON()), r.fulfill({ json: {} })),
  );
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await page.locator('[data-key="tenant.week_starts_on"] select').selectOption('saturday');
  await expect.poll(() => sent).toEqual([{ base_version: 4, changes: { 'tenant.week_starts_on': 'saturday' } }]);
});

test('product build: an agency\'s draft that answers late is never shown nor saved in the next agency', async ({ page }) => {
  const puts: { tenant?: string; body: unknown }[] = [];
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: EXPLAIN }));
  await page.route('**/v1/settings/draft*', async (r) => {
    const tenant = r.request().headers()['x-tenant'];
    if (r.request().method() !== 'GET') return (puts.push({ tenant, body: r.request().postDataJSON() }), r.fulfill({ json: {} }));
    if (tenant === 'a-1') {
      await new Promise((ok) => setTimeout(ok, 2500));
      return r.fulfill({ json: { draft: { base_version: 9, changes: { 'tenant.week_starts_on': 'sunday', 'x.other': 1 } }, version: 9 } }).catch(() => undefined);
    }
    return r.fulfill({ json: { draft: null, version: 2 } });
  });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await page.evaluate(() => (location.hash = '#/agency/b-2/settings'));
  await expect(page.getByTestId('draft-counter')).toHaveAttribute('data-count', '0');
  await page.waitForTimeout(3000);
  await expect(page.getByTestId('draft-counter')).toHaveAttribute('data-count', '0');
  await page.locator('[data-key="tenant.week_starts_on"] select').selectOption('saturday');
  await expect.poll(() => puts).toEqual([{ tenant: 'b-2', body: { base_version: 2, changes: { 'tenant.week_starts_on': 'saturday' } } }]);
});


/** a-1 holds a draft of one and answers at once; b-2 holds none and answers after `slow` ms; saves answer `put`. */
async function twoAgencies(page: Page, put: { status: number; json: unknown }, slow = 0) {
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: EXPLAIN }));
  await page.route('**/v1/settings/draft*', async (r) => {
    if (r.request().method() !== 'GET') return r.fulfill(put);
    if (r.request().headers()['x-tenant'] === 'a-1') return r.fulfill({ json: { draft: { base_version: 3, changes: { 'tenant.week_starts_on': 'sunday' } }, version: 3 } });
    await new Promise((ok) => setTimeout(ok, slow));
    return r.fulfill({ json: { draft: null, version: 2 } }).catch(() => undefined);
  });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await expect(page.locator('[data-key="tenant.week_starts_on"] select')).toHaveValue('sunday');
}

test('product build: while the next agency\'s draft loads, the last agency\'s draft is not shown in it', async ({ page }) => {
  await twoAgencies(page, { status: 200, json: {} }, 2500);
  await page.evaluate(() => (location.hash = '#/agency/b-2/settings'));
  // b-2's live value, at once: its draft has not answered yet
  await expect(page.locator('[data-key="tenant.week_starts_on"] select')).toHaveValue('monday', { timeout: 1500 });
});

test('product build: a save refused in one agency is not said in the next', async ({ page }) => {
  await twoAgencies(page, { status: 409, json: { code: 'record.stale', status: 409 } });
  await page.locator('[data-key="tenant.week_starts_on"] select').selectOption('saturday');
  await expect(page.locator('[data-state="read-only"]')).toBeVisible();
  await page.evaluate(() => (location.hash = '#/agency/b-2/settings'));
  await expect(page.getByTestId('draft-counter')).toHaveAttribute('data-count', '0');
  await expect(page.locator('[data-state="read-only"]')).toHaveCount(0);
});
