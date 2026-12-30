import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const SETTINGS = `#/agency/${T1}/settings`;
const card = (page: Page, key: string) => page.locator(`article[data-key="${key}"]`);
const area = (page: Page, name: RegExp) => page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name }).click();
const advanced = (page: Page) => page.getByRole('button', { name: /^Show advanced settings/ }).click();
const details = (page: Page, key: string) => card(page, key).locator('details.more > summary').click();

test('areas, one card per key with help, key name and the value chain', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const areas = page.getByRole('navigation', { name: 'Areas' });
  // the registry's groups in the registry's order; a key it does not place goes last
  await expect(areas.getByRole('button')).toHaveText([/^Organisation3$/, /^Sessions and series6$/, /^Reports1$/, /^Matching2$/, /^Messages4$/, /^Automations and bulk work1$/, /^Other1$/]);
  // a key with a sentence reads as that sentence: no heading
  await expect(page.locator('article.setting .said > span:first-child')).toHaveText(['Times are read in the ', 'The week starts on ', 'The agency is closed on ']);
  await area(page, /^Sessions/);
  // the advanced key waits, closed
  await expect(page.locator('article.setting')).toHaveCount(4);
  await advanced(page);
  await expect(page.locator('article.setting')).toHaveCount(6);
  const c = card(page, 'occurrence.join_window_minutes');
  await expect(c.getByRole('heading')).toHaveCount(0);
  await expect(c).toContainText('How many minutes early');
  await expect(c.locator('code')).toHaveText('occurrence.join_window_minutes');
  // default, then only the levels that set their own value, the tenant, and each targeted value under it (Details)
  await details(page, 'occurrence.join_window_minutes');
  await expect(c.getByRole('list', { name: 'Where the value comes from' }).getByRole('listitem')).toHaveText(['Built in 10', 'Your agency 15', 'Targeted 20 when mode remote, audience coordinator']);
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Your agency 15');
  // inherited: the default is the active level when no level sets a value
  const late = card(page, 'occurrence.late_alert_minutes');
  await expect(late.locator('.chain li')).toHaveText(['Built in 5', 'Your agency inherits']);
  await expect(late.locator('.chain [aria-current="true"]')).toHaveText('Built in 5');
  await expect(card(page, 'series.retro_edit_days')).toContainText('2 org units set their own value');
  const series = card(page, 'series.max_occurrences');
  // Advanced stays open while the page is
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
  await expect(page.locator('article.setting')).toHaveCount(1);
  await advanced(page);
  await expect(page.locator('article.setting')).toHaveCount(2);
  await expect(page.locator('article.setting h3')).toHaveText(['Longest series']);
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
  await advanced(page);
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
  await details(page, 'occurrence.late_alert_minutes');
  await c.getByRole('button', { name: 'Back to the built-in value' }).click();
  await expect(counter).toHaveText('No changes waiting in settings, look, modules or messages');
  await expect(c.getByText('Not live yet', { exact: true })).toHaveCount(0);
  // a live tenant value reset: removing it is itself a draft change
  const j = card(page, 'occurrence.join_window_minutes');
  await details(page, 'occurrence.join_window_minutes');
  await j.getByRole('button', { name: 'Back to the built-in value' }).click();
  await expect(j.locator('.chain [aria-current="true"]')).toHaveText('Built in 10');
  await expect(counter).toHaveText(/^1 change not live yet\s*Review and publish$/);
  // a pack value is what a reset falls back to when the pack sets one
  await area(page, /^Matching/);
  await advanced(page);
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

// The CI runner has none of this container's fonts: its fallback (DejaVu Sans) is wider, and a sentence's field as wide
// as its longest option (the time zone) pushed the page past 390 px there only (ds-console-5, run of 30 Dec).
test('settings at 390 px in a wider font: no sideways scroll', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 390);
  await page.addStyleTag({ content: '* { font-family: "DejaVu Sans", "Verdana", sans-serif !important; }' });
  await expect(page.locator('article.setting').first()).toBeVisible();
  expect(await noSidewaysScroll(page), 'A SENTENCE CARD STAYS INSIDE 390 PX IN A WIDER FONT').toBe(true);
});

for (const width of WIDTHS)
  test(`settings at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, SETTINGS, width);
    await expect(page.locator('article.setting').first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
    await area(page, /^Sessions/);
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('a sentence with its value in place, what it does under it, and Details: the standard setting, the range, the name for support', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await area(page, /^Sessions/);
  const c = card(page, 'occurrence.join_window_minutes');
  await expect(c.locator('.said > span')).toHaveText(['People can join a session ', ' minutes before it starts.']);
  // the control sits between the two halves, named by the key's label
  await expect(c.locator('.said > span:first-child + input')).toHaveAccessibleName('Join window');
  await expect(c.locator('.effect')).toHaveText('With 15, a session at 14:00 can be joined from 13:45.');
  const more = c.locator('details.more');
  await expect(more).not.toHaveAttribute('open', '');
  await expect(more.locator('.chain')).toBeHidden();
  await details(page, 'occurrence.join_window_minutes');
  await expect(more).toContainText('Standard setting: 10.');
  await expect(more).toContainText('0 – 120');
  await expect(more.locator('code')).toHaveText('occurrence.join_window_minutes');
  await expect(more.locator('.chain')).toBeVisible();
});

test('Undo takes one change out and keeps the others; a key without a sentence keeps its label and help', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const counter = page.getByTestId('draft-counter');
  await area(page, /^Sessions/);
  await card(page, 'occurrence.late_alert_minutes').getByRole('spinbutton').fill('12');
  await card(page, 'series.retro_edit_days').getByRole('spinbutton').fill('9');
  await expect(counter).toHaveText(/^2 changes not live yet/);
  const late = card(page, 'occurrence.late_alert_minutes');
  await late.getByRole('button', { name: 'Undo' }).click();
  await expect(counter).toHaveText(/^1 change not live yet/);
  await expect(late.getByRole('spinbutton')).toHaveValue('5');
  await expect(late.getByRole('button', { name: 'Undo' })).toHaveCount(0);
  // a refused number goes with Undo: the field shows the live value again, no message
  await late.getByRole('spinbutton').fill('1200');
  await expect(late.getByRole('alert')).toBeVisible();
  await late.getByRole('spinbutton').fill('11');
  await late.getByRole('spinbutton').fill('1200');
  await late.getByRole('button', { name: 'Undo' }).click();
  await expect(late.getByRole('spinbutton')).toHaveValue('5');
  await expect(late.getByRole('alert')).toHaveCount(0);
  await expect(card(page, 'series.retro_edit_days').getByRole('button', { name: 'Undo' })).toBeVisible();
  // and with a reset: a refused number typed before it goes too
  await card(page, 'occurrence.join_window_minutes').getByRole('spinbutton').fill('1200');
  // Undo of a live value's reset brings the live value back, nothing waits
  await details(page, 'occurrence.join_window_minutes');
  await card(page, 'occurrence.join_window_minutes').getByRole('button', { name: 'Back to the built-in value' }).click();
  await expect(card(page, 'occurrence.join_window_minutes').getByRole('spinbutton')).toHaveValue('10');
  await expect(card(page, 'occurrence.join_window_minutes').getByRole('alert')).toHaveCount(0);
  await card(page, 'occurrence.join_window_minutes').getByRole('button', { name: 'Undo' }).click();
  await expect(card(page, 'occurrence.join_window_minutes').getByRole('spinbutton')).toHaveValue('15');
  await expect(counter).toHaveText(/^1 change not live yet/);
  await advanced(page);
  await expect(page.getByRole('button', { name: 'Hide advanced settings' })).toHaveAttribute('aria-expanded', 'true');
  const longest = card(page, 'series.max_occurrences');
  await expect(longest.getByRole('heading')).toHaveText('Longest series');
  await expect(longest.locator('details.more')).toHaveCount(0);
});

test('search reads the sentences, the effects and the other words, advanced keys too', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const search = page.getByRole('searchbox', { name: 'Search settings' });
  // "no show" is only one of the late alert's other words
  await search.fill('no show');
  await expect(page.locator('article.setting')).toHaveAttribute('data-key', 'occurrence.late_alert_minutes');
  await search.fill('before it starts');
  await expect(page.locator('article.setting')).toHaveAttribute('data-key', 'occurrence.join_window_minutes');
  await search.fill('13:45');
  await expect(page.locator('article.setting')).toHaveAttribute('data-key', 'occurrence.join_window_minutes');
  // an advanced key is found without opening Advanced
  await search.fill('Longest');
  await expect(page.locator('article.setting')).toHaveAttribute('data-key', 'series.max_occurrences');
  // and beside plain keys that match too: "series" is in two plain keys and the advanced one
  await search.fill('series.');
  await expect(card(page, 'series.retro_edit_days')).toBeVisible();
  await expect(card(page, 'series.max_occurrences')).toBeVisible();
  await expect(page.getByRole('button', { name: /advanced settings/ })).toHaveCount(0);
});

test("product build: a key at the platform level is the platform console's, never listed for the agency", async ({ page }) => {
  const simple = { ...LIVE_ITEM, level: 'simple', sentence: 'Late after {value} minutes.', effect: null, words: null };
  const platform = { ...LIVE_ITEM, key: 'workers.scan_batch', label: 'Scan batch', level: 'platform', sentence: null, effect: null, words: ['scan'], order: 20 };
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [simple, platform] } }));
  await open(page, LIVE, SETTINGS, 1280);
  await expect(card(page, 'occurrence.late_alert_minutes')).toBeVisible();
  await expect(card(page, 'workers.scan_batch')).toHaveCount(0);
  await page.getByRole('searchbox').fill('scan');
  await expect(page.getByText('No setting matches.')).toBeVisible();
  await expect(page.getByRole('button', { name: /advanced/ })).toHaveCount(0);
  await expect(page.getByRole('searchbox')).toHaveAttribute('placeholder', /\b1\b/);
});

test('a sentence holds only a control that shows the value; a feature set or a yes-no keeps its label card', async ({ page }) => {
  const said = (key: string, type: string, extra: Record<string, unknown> = {}) => ({
    ...LIVE_ITEM, key, type, label: `Label of ${key}`, level: 'simple', sentence: `Before {value} after.`, effect: 'What it does.', words: null,
    min: null, max: null, value: null, default: null, levels: { platform: null, pack: null, targeted: [], tenant: null }, ...extra,
  });
  const items = [
    said('a.int', 'int', { value: 3, default: 3, min: 0, max: 9 }),
    said('a.text', 'text', { value: 'x', default: 'x' }),
    said('a.pick', 'text', { value: 'one', default: 'one', options: ['one', 'two'] }),
    said('a.time', 'time_of_day', { value: '08:00', default: '08:00' }),
    said('a.list', 'text_list', { value: ['p'], default: ['p'] }),
    said('a.dates', 'date_list', { value: ['2027-01-01'], default: ['2027-01-01'] }),
    said('a.zone', 'time_zone', { value: 'Europe/Paris', default: 'Europe/Paris' }),
    said('modules.enabled', 'module_set', { value: ['sessions'], default: ['sessions'] }),
    said('identity.self_signup', 'bool', { value: false, default: false }),
  ];
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items } }));
  await open(page, LIVE, SETTINGS, 1280);
  for (const key of ['a.int', 'a.text', 'a.pick', 'a.time', 'a.list', 'a.dates', 'a.zone']) {
    await expect(card(page, key).locator('.said > span').first()).toHaveText('Before ');
    await expect(card(page, key).getByRole('heading')).toHaveCount(0);
  }
  for (const key of ['modules.enabled', 'identity.self_signup']) {
    await expect(card(page, key).getByRole('heading')).toHaveText(`Label of ${key}`);
    await expect(card(page, key).locator('.said')).toHaveCount(0);
    // the value stays in sight on the card
    await expect(card(page, key).locator('.chain')).toBeVisible();
  }
});

test('a yes-or-no setting is set on its card with a checkbox, and reads Yes or No; a feature set stays on its own page', async ({ page }) => {
  const one = (key: string, type: string, value: unknown) => ({
    ...LIVE_ITEM, key, type, label: `Label of ${key}`, level: 'simple', sentence: null, effect: null, words: null, min: null, max: null,
    value, default: value, levels: { platform: value, pack: null, targeted: [], tenant: null },
  });
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [one('identity.self_signup', 'bool', false), one('modules.enabled', 'module_set', ['sessions'])] } }));
  await open(page, LIVE, SETTINGS, 1280);
  const box = card(page, 'identity.self_signup').getByRole('checkbox', { name: 'Label of identity.self_signup' });
  await expect(box).not.toBeChecked();
  await expect(card(page, 'identity.self_signup')).not.toContainText('Changed on Modules');
  await expect(card(page, 'identity.self_signup').locator('.yes-no')).toHaveText('No');
  // the value chain says it in words, never "false"
  await expect(card(page, 'identity.self_signup').locator('.chain')).toContainText('No');
  await expect(card(page, 'identity.self_signup').locator('.chain')).not.toContainText('false');
  // a feature set is still changed on Modules & automations
  await expect(card(page, 'modules.enabled')).toContainText('Changed on Modules & automations');
  await expect(card(page, 'modules.enabled').getByRole('checkbox')).toHaveCount(0);
  // where changes can be kept (the fixtures build), ticking it is a change of the draft
  await page.unrouteAll();
  await page.route('**/assets/settings-explain-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify({ version: 3, items: [{ ...one('identity.self_signup', 'bool', false), can_edit: true }] })};` }));
  await page.goto('about:blank');
  await open(page, FIXTURES, SETTINGS, 1280);
  await box.check();
  await expect(card(page, 'identity.self_signup').locator('.yes-no')).toHaveText('Yes');
  await expect(card(page, 'identity.self_signup').locator('.chain')).toContainText('Yes');
  await box.uncheck();
  await expect(card(page, 'identity.self_signup').locator('.yes-no')).toHaveText('No');
});

test('read only: a change waiting on a key the role cannot change has no Undo', async ({ page }) => {
  await page.addInitScript(() => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify({ 'bulk.max_items': 5 })));
  await open(page, FIXTURES, SETTINGS, 1280);
  await area(page, /^Automations/);
  const c = card(page, 'bulk.max_items');
  await expect(c.getByText('Not live yet', { exact: true })).toBeVisible();
  await expect(c.getByRole('button', { name: 'Undo' })).toHaveCount(0);
});

test('product build: an area of platform keys only is not listed; a capped value says why beside the sentence', async ({ page }) => {
  const capped = { ...CAPPED_ITEM, level: 'simple', sentence: 'At most {value} times.', effect: null, words: null };
  const platform = { ...LIVE_ITEM, key: 'workers.scan_batch', level: 'platform', sentence: null, effect: null, words: null, group: { id: 'workers', label: 'Workers', order: 9 } };
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [capped, platform] } }));
  await open(page, LIVE, SETTINGS, 1280);
  await expect(page.getByRole('navigation', { name: 'Areas' }).getByRole('button')).toHaveText([/^Séances et séries|^Sessions/]);
  const c = card(page, 'series.max_occurrences');
  await expect(c.getByRole('spinbutton')).toHaveValue('120');
  await expect(c.locator(':scope > .when')).toHaveText("capped to 120, the platform's limit");
});

test('a list with its choices is one box per choice, in the order stored; the draft holds a list, never one word', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await area(page, /^Sessions/);
  await advanced(page);
  const c = card(page, 'occurrence.missing_alerts');
  const choices = c.getByRole('group', { name: 'Who is reported when they have not joined, or are late' });
  await expect(choices.getByRole('checkbox'), 'A LIST OF CHOICES IS A SELECT OF ONE').toHaveCount(2);
  await expect(c.locator('select')).toHaveCount(0);
  await expect(choices.getByRole('checkbox', { name: 'pupil' })).toBeChecked();
  await choices.getByRole('checkbox', { name: 'provider' }).uncheck();
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Your agency pupil');
  // the stored order is kept, since some lists run in it (assignment.rules): one ticked again goes at the end
  await choices.getByRole('checkbox', { name: 'pupil' }).uncheck();
  await choices.getByRole('checkbox', { name: 'provider' }).check();
  await choices.getByRole('checkbox', { name: 'pupil' }).check();
  await expect(c.locator('.chain [aria-current="true"]'), 'THE STORED ORDER IS REWRITTEN').toHaveText('Your agency provider, pupil');
});

test('product build: a list of pairs is shown as stored, with no box that would drop its names', async ({ page }) => {
  // training.groups as a local run of the seeded server serves it, with the agency's own two pairs
  const pairs = {"key": "training.groups", "type": "text_list", "label": "Group of each mode on the training platform", "secret": false, "confirm": false, "pairs": true, "value": ["remote=G-11", "in_person=G-22"], "source": "tenant", "default": [], "levels": {"platform": null, "pack": null, "targeted": [], "tenant": ["remote=G-11", "in_person=G-22"], "groups": []}, "safety": null, "ambiguous": [], "units_gone": [], "in_record": null, "ceiling": null, "min": null, "max": 100, "options": ["in_person", "remote"], "org_unit_overrides": 0, "can_edit": true, "group": {"id": "training", "label": "Training platform", "order": 16}, "order": 20, "risk": "medium", "help": "The platform's own id of the group for each way of teaching, as mode=group. People with no group are not enrolled.", "level": "advanced", "sentence": null, "effect": null, "words": null};
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { version: 3, items: [LIVE_ITEM, pairs] } }));
  await open(page, LIVE, SETTINGS, 1280);
  // its area holds advanced keys only: shown without the toggle
  await area(page, /^Training/);
  const c = card(page, 'training.groups');
  await expect(c.locator('[data-pairs]')).toHaveText('remote=G-11, in_person=G-22');
  await expect(c.getByRole('checkbox'), 'A PAIR LIST GETS BOXES THAT DROP ITS NAMES').toHaveCount(0);
  await expect(c.locator('input, select')).toHaveCount(0);
});
