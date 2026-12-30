import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

// Factory-table pages, part a: each entry shows its own published changes, read from the agency's versions
// (GET /v1/settings/versions, each version with every tenant value), and says so when they cannot be read.
const T1 = '00000000-0000-4000-8000-00000000a001';
const SETTINGS = `#/agency/${T1}/settings`;
const card = (page: Page, key: string) => page.locator(`[data-key="${key}"]`);
const changes = async (page: Page, key: string) => {
  const c = card(page, key);
  await c.locator('summary').click();
  return c.locator('.entry-history li');
};

test("a setting's details list its own changes, newest first, each with its version, day and reason", async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await page.getByRole('searchbox', { name: 'Search settings' }).fill('proposals');
  await expect(await changes(page, 'matching.proposals_max'), 'HISTORY: EACH CHANGE OF THIS ENTRY ONLY, NEWEST FIRST').toHaveText([
    'Version 6, 2026-12-18: 2 to 3 · Winter timetable',
    'Version 5, 2026-12-14: the standard to 2 · Pack upgrade 1.3 to 1.4',
  ]);
});

/** One key as GET /v1/settings/explain answers it. */
const ITEM = {
  key: 'occurrence.late_alert_minutes', type: 'int', label: 'Late alert', secret: false, value: 9, source: 'tenant', default: 5,
  levels: { platform: null, pack: 7, targeted: [], tenant: 9 }, ceiling: null, min: 0, max: 120, options: [], org_unit_overrides: 0,
  can_edit: true, group: { id: 'sessions', label: 'Sessions', order: 1 }, order: 10, risk: 'low', help: 'Minutes after the start.',
};
const version = (n: number, overlay: Record<string, unknown>, reason: string) => ({
  version: n, reason, reason_generated: false, published_by: '00000000-0000-4000-8000-0000000000a1', published_at: `2026-12-2${n}T10:00:00Z`, restored_from: null, overlay,
});

test('product build: the history is read from the served versions, and a value put back counts as a change', async ({ page }) => {
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 4, items: [ITEM] } }));
  await page.route('**/v1/settings/versions**', (r) =>
    r.fulfill({ json: { version: 4, items: [version(4, { 'occurrence.late_alert_minutes': 9 }, 'Back'), version(3, {}, 'Standard again'), version(2, { 'occurrence.late_alert_minutes': 9 }, 'Later'), version(1, { 'x.other': 1 }, 'First')] } }),
  );
  await open(page, LIVE, SETTINGS, 1280);
  await expect(await changes(page, 'occurrence.late_alert_minutes'), 'HISTORY: READ FROM THE SERVED VERSIONS').toHaveText([
    'Version 4, 2026-12-24: the standard to 9 · Back',
    'Version 3, 2026-12-23: 9 to the standard · Standard again',
    'Version 2, 2026-12-22: the standard to 9 · Later',
  ]);
});

test('product build: versions that cannot be read show the history as not connected, never a guess', async ({ page }) => {
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 4, items: [ITEM] } }));
  await page.route('**/v1/settings/versions**', (r) => r.fulfill({ status: 503, json: { code: 'unavailable', message: 'down' } }));
  await open(page, LIVE, SETTINGS, 1280);
  const c = card(page, 'occurrence.late_alert_minutes');
  await c.locator('summary').click();
  await expect(c.locator('[data-history="off"]'), 'HISTORY: NOT CONNECTED WHEN THE VERSIONS ARE NOT READ').toHaveText('The history is not connected: the versions could not be read.');
  await expect(c.locator('.entry-history')).toHaveCount(0);
});

test('product build: a value saved since the newest version, which no version holds, is said, never "not changed"', async ({ page }) => {
  // a direct save (a list confirmed by name, PUT /v1/settings) keeps no version: the tenant value 9 is in none
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 5, items: [ITEM] } }));
  await page.route('**/v1/settings/versions**', (r) => r.fulfill({ json: { version: 5, items: [version(2, { 'x.other': 2 }, 'Later'), version(1, { 'x.other': 1 }, 'First')] } }));
  await open(page, LIVE, SETTINGS, 1280);
  const c = card(page, 'occurrence.late_alert_minutes');
  await c.locator('summary').click();
  await expect(c.locator('[data-history="unversioned"]'), 'HISTORY: A CHANGE SINCE THE NEWEST VERSION IS SAID').toHaveText('Changed since, without a version: the standard to 9');
  await expect(c.locator('.entry-history')).not.toContainText('Not changed since the first version.');
});

test('product build: a change inside a map that reads alike on both sides says only that it changed', async ({ page }) => {
  const texts = (s: string) => ({ welcome: { email: { en: s } } });
  const map = { ...ITEM, key: 'messaging.texts', type: 'message_texts', value: texts('Hello again'), default: {}, levels: { platform: null, pack: null, targeted: [], tenant: texts('Hello again') }, min: null, max: null };
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [map] } }));
  await page.route('**/v1/settings/versions**', (r) =>
    r.fulfill({ json: { version: 3, items: [version(3, { 'messaging.texts': texts('Hello again') }, 'Reworded'), version(2, { 'messaging.texts': texts('Hello') }, 'First text')] } }),
  );
  await open(page, LIVE, SETTINGS, 1280);
  await expect(await changes(page, 'messaging.texts'), 'HISTORY: A CHANGE THAT READS ALIKE SAYS ONLY THAT IT CHANGED').toHaveText([
    'Version 3, 2026-12-23: changed · Reworded',
    'Version 2, 2026-12-22: the standard to 1 of its own · First text',
  ]);
});

test('product build: an agency with no version yet and a value saved directly says it changed, never "not changed"', async ({ page }) => {
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 2, items: [ITEM] } }));
  await page.route('**/v1/settings/versions**', (r) => r.fulfill({ json: { version: 2, items: [] } }));
  await open(page, LIVE, SETTINGS, 1280);
  const c = card(page, 'occurrence.late_alert_minutes');
  await c.locator('summary').click();
  await expect(c.locator('[data-history="unversioned"]'), 'HISTORY: A CHANGE WITH NO VERSION YET IS SAID').toHaveText('Changed since, without a version: the standard to 9');
  await expect(c.locator('.entry-history')).not.toContainText('Not changed since the first version.');
});
