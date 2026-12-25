import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const SETTINGS = `#/agency/${T1}/settings`;
const card = (page: Page, key: string) => page.locator(`article[data-key="${key}"]`);
const area = (page: Page, name: RegExp) => page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name }).click();

test('areas, one card per key with help, key name and the value chain', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const areas = page.getByRole('navigation', { name: 'Areas' });
  // the registry's groups in the registry's order; a key it does not place goes last
  await expect(areas.getByRole('button')).toHaveText([/^Organisation3$/, /^Sessions and series5$/, /^Reports1$/, /^Matching2$/, /^Messages4$/, /^Automations and bulk work1$/, /^Other1$/]);
  await expect(page.locator('article.setting h3')).toHaveText(['Time zoneHigh impact', 'Week starts on', 'Closed days']);
  await area(page, /^Sessions/);
  await expect(page.locator('article.setting')).toHaveCount(5);
  const c = card(page, 'occurrence.join_window_minutes');
  await expect(c.getByRole('heading')).toHaveText('Join window');
  await expect(c).toContainText('How many minutes early');
  await expect(c.locator('code')).toHaveText('occurrence.join_window_minutes');
  // default, then only the levels that set their own value, the tenant, and each targeted value under it
  await expect(c.getByRole('list', { name: 'Where the value comes from' }).getByRole('listitem')).toHaveText(['Built in 10', 'Your agency 15', 'Targeted 20 when mode remote, audience coordinator']);
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Your agency 15');
  // inherited: the default is the active level when no level sets a value
  const late = card(page, 'occurrence.late_alert_minutes');
  await expect(late.locator('.chain li')).toHaveText(['Built in 5', 'Your agency inherits']);
  await expect(late.locator('.chain [aria-current="true"]')).toHaveText('Built in 5');
  await expect(card(page, 'series.retro_edit_days')).toContainText('2 org units set their own value');
  const series = card(page, 'series.max_occurrences');
  await expect(series.locator('.chain li')).toHaveText(['Built in 200', 'Platform 200', 'Your agency 120']);
  await expect(series).toContainText('1 – 200 (the platform\'s limit)');
  // a pack's own value sits between the default and the tenant
  await area(page, /^Matching/);
  await expect(card(page, 'matching.proposals_max').locator('.chain li')).toHaveText(['Built in 5', 'Standard setting 4', 'Your agency 3']);
});

test('search spans every area; "only changed from pack" keeps keys with a tenant value', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await page.getByRole('searchbox', { name: 'Search settings' }).fill('quiet');
  await expect(page.locator('article.setting')).toHaveCount(2);
  await page.getByRole('searchbox').fill('');
  await area(page, /^Sessions/);
  await page.getByRole('button', { name: 'Only what we changed' }).click();
  await expect(page.getByRole('button', { name: 'Only what we changed' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('article.setting')).toHaveCount(2);
  await expect(page.locator('article.setting h3')).toHaveText(['Join window', 'Longest series']);
  await page.getByRole('searchbox').fill('nothing like this');
  await expect(page.getByText('No setting matches.')).toBeVisible();
});

test('controls by type: number with range, select of allowed values, time, list, secret hidden', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await area(page, /^Sessions/);
  const n = card(page, 'occurrence.late_alert_minutes').getByRole('spinbutton', { name: 'Late alert after' });
  await expect(n).toHaveAttribute('min', '0');
  await expect(n).toHaveAttribute('max', '120');
  await expect(card(page, 'series.closed_day_policy').getByRole('combobox').locator('option')).toHaveText(['skip', 'allow']);
  await area(page, /^Messages/);
  await expect(card(page, 'messaging.quiet_hours_start').locator('input[type="time"]')).toHaveValue('20:00');
  await expect(card(page, 'messaging.test_recipients').getByRole('list', { name: 'Test recipients' })).toContainText('admin@example.test');
  await area(page, /^Other/);
  const secret = card(page, 'integrations.video_api_key');
  await expect(secret).toContainText('Hidden');
  await expect(secret.locator('input, select, .chain')).toHaveCount(0);
});

test('an edit goes to the draft: badge, counter, chain; out of range is refused; reset drops it', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const counter = page.getByTestId('draft-counter');
  await expect(counter).toHaveText('No changes waiting in settings, look, modules or messages');
  await area(page, /^Sessions/);
  const c = card(page, 'occurrence.late_alert_minutes');
  const n = c.getByRole('spinbutton');
  await n.fill('500');
  await expect(c.getByRole('alert')).toHaveText('Must be a whole number from 0 to 120');
  await expect(counter).toHaveText('No changes waiting in settings, look, modules or messages');
  await n.fill('12');
  await expect(c.getByText('Not live yet', { exact: true })).toBeVisible();
  await expect(counter).toHaveText(/^1 change not live yet\s*Review and publish$/);
  await expect(counter.getByRole('link')).toHaveAttribute('href', `#/agency/${T1}/publish`);
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Your agency 12');
  await c.getByRole('button', { name: 'Back to the built-in value' }).click();
  await expect(counter).toHaveText('No changes waiting in settings, look, modules or messages');
  await expect(c.getByText('Not live yet', { exact: true })).toHaveCount(0);
  // a live tenant value reset: removing it is itself a draft change
  const j = card(page, 'occurrence.join_window_minutes');
  await j.getByRole('button', { name: 'Back to the built-in value' }).click();
  await expect(j.locator('.chain [aria-current="true"]')).toHaveText('Built in 10');
  await expect(counter).toHaveText(/^1 change not live yet\s*Review and publish$/);
  // a pack value is what a reset falls back to when the pack sets one
  await area(page, /^Matching/);
  const m = card(page, 'matching.proposals_max');
  await m.getByRole('button', { name: 'Back to the standard setting' }).click();
  await expect(m.locator('.chain [aria-current="true"]')).toHaveText('Standard setting 4');
  await expect(counter).toHaveText(/^2 changes not live yet\s*Review and publish$/);
  // the draft is kept for the tab
  await page.reload();
  await expect(page.getByTestId('draft-counter')).toHaveText(/^2 changes not live yet\s*Review and publish$/);
});

test('a key the role cannot change is read only', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await area(page, /^Automations/);
  const c = card(page, 'bulk.max_items');
  await expect(c.getByRole('spinbutton')).toBeDisabled();
  await expect(c).toContainText('Your role cannot change this');
});

/** One key as GET /v1/settings/explain answers it (crates/server/src/settings_explain.rs). */
const LIVE_ITEM = {
  key: 'occurrence.late_alert_minutes', type: 'int', label: 'Alerte de retard', secret: false, value: 9, source: 'tenant', default: 5,
  levels: { platform: null, pack: 7, targeted: [], tenant: 9 }, ceiling: null, min: 0, max: 120, options: [], org_unit_overrides: 0,
  can_edit: true, group: { id: 'sessions', label: 'Séances et séries', order: 1 }, order: 10, risk: 'low', help: 'Minutes après le début.',
};

/** A tenant value stored as 150 before the platform lowered the ceiling to 120: `value` is capped, `levels` is not. */
const CAPPED_ITEM = {
  ...LIVE_ITEM, key: 'series.max_occurrences', label: 'Série la plus longue', value: 120, default: 200, ceiling: 120, min: 1, max: 120,
  levels: { platform: 120, pack: null, targeted: [], tenant: 150 }, order: 40,
};

test('product build: settings read the live endpoint with the token, the tenant and the language', async ({ page }) => {
  const asked: { url: string; auth?: string; tenant?: string }[] = [];
  await page.route('**/v1/settings/explain**', (r) => {
    const h = r.request().headers();
    asked.push({ url: r.request().url(), auth: h.authorization, tenant: h['x-tenant'] });
    return r.fulfill({ json: { version: 3, items: [LIVE_ITEM, CAPPED_ITEM] } });
  });
  await open(page, LIVE, SETTINGS, 1280, '?locale=fr');
  await expect(card(page, 'occurrence.late_alert_minutes').getByRole('heading')).toHaveText('Alerte de retard');
  await expect(card(page, 'occurrence.late_alert_minutes').locator('.chain li')).toHaveText(['Intégré 5', 'Réglage standard 7', 'Votre agence 9']);
  expect(asked).toEqual([{ url: expect.stringMatching(/\/v1\/settings\/explain\?locale=fr$/), auth: 'Bearer test-token', tenant: T1 }]);
  // the token and the tenant go to the console's own origin (the API's), never elsewhere
  expect(new URL(asked[0].url).origin).toBe(new URL(LIVE).origin);
  // a stored value above a lowered ceiling: the card shows the effective value, and says why
  const capped = card(page, 'series.max_occurrences');
  await expect(capped.getByRole('spinbutton')).toHaveValue('120');
  await expect(capped.locator('.chain [aria-current="true"]')).toHaveText('Votre agence 150ramenée à 120, la limite de la plateforme');
  // read only until the draft endpoint lands, and never a fixture value
  await expect(page.locator('[data-state="read-only"]')).toBeVisible();
  await expect(page.getByText('Join window')).toHaveCount(0);
});

/** A map value (messaging.texts: template, variant, channel, language, text; `{}` by default), as kmsg's registry declares it. */
const TEXTS_ITEM = {
  ...LIVE_ITEM, key: 'messaging.texts', type: 'message_texts', label: 'Own texts', min: null, max: null, default: {}, order: 46,
  value: { reminder: { standard: { email: { en: 'See you {when}', fr: 'À {when}' } }, report: { standard: { sms: { en: 'Report ready' } } } } },
  levels: { platform: null, pack: null, targeted: [], tenant: { reminder: { standard: { email: { en: 'See you {when}', fr: 'À {when}' } }, report: { standard: { sms: { en: 'Report ready' } } } } } },
};

test('a map value reads as how many it holds, never "[object Object]", and is changed on its own page', async ({ page }) => {
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [TEXTS_ITEM, { ...TEXTS_ITEM, key: 'x.empty_map', value: {}, source: 'default', levels: { platform: null, pack: null, targeted: [], tenant: null } }] } }));
  await open(page, LIVE, SETTINGS, 1280);
  const texts = card(page, 'messaging.texts');
  await expect(texts.locator('.chain li')).toHaveText(['Built in none of its own', 'Your agency 3 of its own']);
  await expect(texts).toContainText('Changed on Messages');
  await expect(card(page, 'x.empty_map').locator('.chain li').first()).toHaveText('Built in none of its own');
  await expect(page.locator('body')).not.toContainText('[object Object]');
});

test('product build: a refused read shows the error, never a fixture value', async ({ page }) => {
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ status: 403, json: { code: 'access.denied' } }));
  await open(page, LIVE, SETTINGS, 1280);
  await expect(page.locator('main.content [role="alert"]')).toHaveText("Your role can't see this.");
  await expect(page.locator('article.setting')).toHaveCount(0);
});

for (const width of WIDTHS)
  test(`settings at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, SETTINGS, width);
    await expect(page.locator('article.setting').first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
    await area(page, /^Sessions/);
    expect(await noSidewaysScroll(page)).toBe(true);
  });
