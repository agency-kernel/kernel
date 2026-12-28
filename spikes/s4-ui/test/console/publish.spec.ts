import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = (page: string) => `#/agency/${T1}/${page}`;
const seed = (page: Page, draft: Record<string, unknown>) =>
  page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), draft);

test('the draft as a diff: now → after for settings, theme, messages and modules; leave one out', async ({ page }) => {
  await seed(page, {
    'occurrence.join_window_minutes': 20,
    'matching.proposals_max': null,
    'brand.palette': { set: { 'ref.color.primary.600': '#7a2a10' } },
    'messaging.texts': { 'message.occurrence.reminder': { default: { sms: { en: 'Hi! {title} starts at {starts_at}. Reply STOP to opt out.' } } }, 'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } }, default: { sms: { en: 'Moved: {title}' } } } },
    'automations.paused': ['session_moved'],
  });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.getByRole('heading', { name: 'Not live yet · 5 changes' })).toBeVisible();
  const row = (k: string) => page.locator(`tr[data-key="${k}"]`);
  await expect(row('occurrence.join_window_minutes').locator('td.val')).toHaveText(['15', '20']);
  await expect(row('matching.proposals_max').locator('td.val')).toHaveText(['3', 'Inherited value (4)']);
  // the agency's colours read as its main and second colour, now and after
  await expect(row('brand.palette').locator('td.val')).toHaveText(['Main #9c3a1a, second #9c3a1a', 'Main #7a2a10, second #2d6a5a']);
  // one row for every text, naming the one it changes
  await expect(row('messaging.texts').locator('td.val')).toHaveText(['2 of its own', '3 of its own']);
  await expect(row('messaging.texts')).toContainText('Session moved · SMS · EN');
  await expect(row('messaging.texts')).not.toContainText('Session reminder');
  await expect(row('automations.paused').locator('td.val')).toHaveText(['—', 'Session moved']);
  await row('matching.proposals_max').getByRole('button', { name: 'Leave out Proposals shown' }).click();
  await expect(page.getByRole('heading', { name: 'Not live yet · 4 changes' })).toBeVisible();
  await expect(page.locator('.left-out')).toHaveText('1 change left out, kept for later. Put back');
  await expect(page.locator('[data-check]')).toHaveCount(3);
  await expect(page.locator('[data-check][data-ok="false"]')).toHaveCount(0);
});

test('publish needs a reason and passing checks; success banner, history, restore', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  const publish = page.getByRole('button', { name: 'Publish version 8' });
  await expect(publish).toBeDisabled();
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Families asked for more time to join');
  await expect(publish).toBeEnabled();
  await publish.click();
  await expect(page.getByRole('status')).toContainText('Version 8 is live.');
  await expect(page.locator('[data-version="8"]')).toContainText('Live');
  await expect(page.locator('[data-version="8"]')).toContainText('1 change · reason: Families asked for more time to join');
  await expect(page.getByRole('heading', { name: 'Not live yet · 0 changes' })).toBeVisible();
  await page.getByRole('status').getByRole('button', { name: 'Restore version 7' }).click();
  await expect(page.locator('[data-version="9"]')).toContainText('Restore of version 7');
  await expect(page.locator('[data-version="9"]')).toContainText('Live');
});

test('a pack of the modern look is drawn before the agency’s colours are checked over it (bop)', async ({ page }) => {
  await page.route('**/assets/config-theme-*.js', async (route) => {
    const r = await route.fetch();
    await route.fulfill({ response: r, body: (await r.text()).replace('pack:{id:', 'pack:{look:`modern`,brand:{color:`#0f766e`},id:') });
  });
  await seed(page, { 'brand.palette': { set: { 'ref.color.neutral.900': '#eeeeee', 'ref.color.primary.600': '#ffff00' } } });
  await open(page, FIXTURES, at('publish'), 1280);
  // the check itself, not its not-yet-checked state while the theme loads
  await expect(page.locator('[data-check="contrast"]'), 'THE AGENCY’S COLOURS ARE DROPPED IN A LOOK OF ITS OWN').toContainText(/Theme contrast too low in: .*Light/);
});

test('a failing check blocks publish: theme contrast', async ({ page }) => {
  await seed(page, { 'brand.palette': { set: { 'ref.color.neutral.900': '#fff0e0' } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="contrast"]')).toHaveAttribute('data-ok', 'false');
  // the schemes by their names, not their ids
  await expect(page.locator('[data-check="contrast"]')).toContainText(/Theme contrast too low in: .*Light/);
  await expect(page.locator('[data-check="contrast"]')).not.toContainText(/\blight\b|high-contrast/);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Lighter text');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
});

test('scheduled publish: needs a time, then shows as scheduled', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Tonight');
  await page.getByRole('radio', { name: 'At a set time' }).check();
  const publish = page.getByRole('button', { name: 'Publish version 8' });
  await expect(publish).toBeDisabled();
  await page.getByLabel('Publish at').fill('2026-12-21T22:00');
  await publish.click();
  // a wall time in the tenant's zone (tenant.time_zone: Europe/Paris), sent with that zone's offset then
  await expect(page.getByLabel('Publish at')).toHaveAccessibleName('Publish at (Europe/Paris)');
  await expect(page.getByRole('status')).toContainText('Version 8 is scheduled for Dec 21, 2026, 10:00 PM Europe/Paris (UTC+01:00).');
  await expect(page.locator('[data-version="8"] [data-at]')).toHaveAttribute('data-at', '2026-12-21T22:00:00+01:00');
  await expect(page.locator('[data-version="7"]')).toContainText('Live');
});

test('a summer time keeps its own offset, and a drafted time zone is the one used', async ({ page }) => {
  await seed(page, { 'tenant.time_zone': 'America/New_York' });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('New zone');
  await page.getByRole('radio', { name: 'At a set time' }).check();
  await page.getByLabel('Publish at').fill('2027-07-01T09:30');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await expect(page.locator('[data-version="8"] [data-at]')).toHaveAttribute('data-at', '2027-07-01T09:30:00-04:00');
});

test('a check whose data has not loaded does not pass: publish stays blocked', async ({ page }) => {
  // the theme cannot load (its chunk refused): a theme change in the draft must not read as checked
  await page.route('**/assets/config-theme-*.js', (r) => r.abort());
  await seed(page, { 'brand.palette': { set: { 'ref.color.primary.600': '#7a2a10' } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('New primary');
  const contrast = page.locator('[data-check="contrast"]');
  await expect(contrast).toHaveAttribute('data-ok', 'false');
  await expect(contrast).toContainText('not checked yet');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
});

test('a tenant with no version yet publishes version 1', async ({ page }) => {
  await page.route('**/assets/config-versions-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: 'export default { version: 0, items: [] };' }));
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.getByRole('button', { name: 'Publish version 1' })).toBeVisible();
});

test('the change bar leads here from settings', async ({ page }) => {
  await open(page, FIXTURES, at('settings'), 1280);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Sessions/ }).click();
  await page.locator('article[data-key="occurrence.late_alert_minutes"]').getByRole('spinbutton').fill('9');
  await page.getByTestId('draft-counter').getByRole('link').click();
  await expect(page.locator('tr[data-key="occurrence.late_alert_minutes"] td.val')).toHaveText(['5', '9']);
});

test('the history reads the server\'s versions: counts from the overlays, the publisher under Details', async ({ page }) => {
  await open(page, FIXTURES, at('publish'), 1280);
  const v = (n: number) => page.locator(`.history [data-version="${n}"]`);
  // 7 changes one value from 6, 6 three from 5, 5 five from nothing
  await expect(v(7).locator('.what')).toHaveText('1 change · reason: Quieter evenings');
  await expect(v(6).locator('.what')).toHaveText('3 changes · reason: Winter timetable');
  await expect(v(5).locator('.what')).toHaveText('5 changes · reason: Pack upgrade 1.3 to 1.4');
  await expect(v(7).locator('.chip.status-live')).toBeVisible();
  await expect(v(7).locator('.range')).toHaveText('Dec 21, 2026, 2:48 PM Europe/Paris');
  await expect(v(7).locator('details.support')).toContainText('00000000-0000-4000-8000-0000000000a1');
});

test('product build: the history comes from GET /v1/settings/versions; publishing waits for the draft', async ({ page }) => {
  const asked: string[] = [];
  await page.route('**/v1/settings/versions*', (r) => {
    asked.push(r.request().headers()['x-tenant'] ?? '');
    return r.fulfill({ json: { version: 2, items: [
      { version: 2, reason: 'Later start', published_by: 'u-2', published_at: '2026-12-20T10:00:00Z', restored_from: null, overlay: { 'occurrence.join_window_minutes': 20 } },
      { version: 1, reason: 'First', published_by: 'u-1', published_at: '2026-12-19T10:00:00Z', restored_from: null, overlay: { 'occurrence.join_window_minutes': 15, 'series.max_occurrences': 100 } },
    ] } });
  });
  await open(page, LIVE, at('publish'), 1280);
  await expect(page.locator('.history [data-version="2"] .what')).toHaveText('2 changes · reason: Later start');
  await expect(page.locator('.history [data-version="2"] .chip.status-live')).toBeVisible();
  expect(asked).toContain(T1);
  await expect(page.getByText('GET /v1/settings/draft').first()).toBeVisible();
});

for (const width of WIDTHS)
  test(`publish at ${width} px: no sideways scroll`, async ({ page }) => {
    await seed(page, { 'occurrence.join_window_minutes': 20, 'messaging.texts': { 'message.occurrence.reminder': { default: { sms: { en: 'Hi! {title} starts at {starts_at}. Reply STOP to opt out.' } } }, 'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } }, default: { sms: { en: 'Moved: {title}' } } } } });
    await open(page, FIXTURES, at('publish'), width);
    // the draft's diff, not the agency's activity below it
    await expect(page.locator('.publish-main').getByRole('table')).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('the "now" column is the effective value: a stored value above a lowered ceiling shows as the ceiling', async ({ page }) => {
  // the tenant stored 150 before the platform lowered the ceiling to 120: the kernel answers value 120, levels.tenant 150
  const explain = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-explain.json', import.meta.url), 'utf8'));
  const series = explain.items.find((x: { key: string }) => x.key === 'series.max_occurrences');
  Object.assign(series, { value: 120, ceiling: 120, max: 120, levels: { ...series.levels, platform: 120, tenant: 150 } });
  await page.route('**/assets/settings-explain-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(explain)};` }));
  await seed(page, { 'series.max_occurrences': 100 });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('tr[data-key="series.max_occurrences"] td.val')).toHaveText(['120', '100']);
});

test('a map value reads as how many it holds, never "[object Object]": a reset of the agency\'s own texts', async ({ page }) => {
  // messaging.texts (kmsg's message-texts): template, variant, channel, language, text; {} by default
  const explain = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-explain.json', import.meta.url), 'utf8'));
  const own = { reminder: { standard: { email: { en: 'See you {when}', fr: 'À {when}' } } }, report: { standard: { sms: { en: 'Report ready' } } } };
  const like = explain.items.find((x: { key: string }) => x.key === 'series.max_occurrences');
  explain.items.push({ ...like, key: 'messaging.texts', type: 'message_texts', label: 'Own texts', value: own, default: {}, min: null, max: null, ceiling: null, levels: { platform: null, pack: null, targeted: [], tenant: own } });
  await page.route('**/assets/settings-explain-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(explain)};` }));
  await seed(page, { 'messaging.texts': null });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('tr[data-key="messaging.texts"] td.val')).toHaveText(['3 of its own', /none of its own/]);
  await expect(page.locator('body')).not.toContainText('[object Object]');
});

/** A fixture chunk of the fixtures build refused, as a failed read would be. */
const refuse = (page: Page, fixture: string) => page.route(`**/assets/${fixture}-*.js`, (r) => r.abort());
const later = async (page: Page, reason: string) => {
  await page.getByRole('textbox', { name: /^Reason/ }).fill(reason);
  await page.getByRole('radio', { name: 'At a set time' }).check();
};

test('the range check does not pass while settings have not loaded', async ({ page }) => {
  await refuse(page, 'settings-explain');
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="range"]')).toHaveAttribute('data-ok', 'false');
  await page.getByRole('textbox', { name: /^Reason/ }).fill('More time');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
});

test('the variables check does not pass while messages have not loaded', async ({ page }) => {
  await refuse(page, 'config-messages');
  await seed(page, { 'messaging.texts': { 'message.occurrence.reminder': { default: { sms: { en: 'Hi! {title} starts at {starts_at}. Reply STOP to opt out.' } } }, 'message.occurrence.moved': { for_guardian: { sms: { en: "Your child's {title} now starts at {starts_at}" } }, default: { sms: { en: 'Moved: {title}' } } } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="variables"]')).toHaveAttribute('data-ok', 'false');
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Shorter');
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
});

test('a drafted text naming a variable its template lacks fails the variables check', async ({ page }) => {
  await seed(page, { 'messaging.texts': { 'message.occurrence.moved': { default: { sms: { en: 'Moved: {nope}' } } } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="variables"]')).toHaveAttribute('data-ok', 'false');
  await expect(page.locator('[data-check="variables"]')).toContainText('A message names a variable its template does not have');
});

test('the variables check reads every drafted text: a bad one in a second template, second channel, second language fails it', async ({ page }) => {
  await seed(page, { 'messaging.texts': { 'message.occurrence.reminder': { default: { sms: { en: 'At {starts_at}' } } }, 'message.occurrence.moved': { default: { sms: { en: 'Moved: {title}' }, email: { en: 'Moved: {title}', fr: 'Déplacé : {nope}' } } } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="variables"]')).toHaveAttribute('data-ok', 'false');
});

test('a fixture that cannot load shows an error, not a page stuck loading', async ({ page }) => {
  await refuse(page, 'settings-explain');
  await open(page, FIXTURES, at('settings'), 1280);
  await expect(page.locator('main.content [role="alert"]')).toContainText('Could not load this page');
});

test('no schedule while the tenant\'s time zone is unknown', async ({ page }) => {
  await refuse(page, 'settings-explain');
  await seed(page, { 'brand.palette': { set: { 'ref.color.primary.600': '#7a2a10' } } });
  await open(page, FIXTURES, at('publish'), 1280);
  await later(page, 'New primary');
  await expect(page.getByRole('alert').filter({ hasText: 'time zone has not loaded' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeDisabled();
  // publishing now needs no zone
  await page.getByRole('radio', { name: 'Now' }).check();
  await expect(page.getByRole('button', { name: 'Publish version 8' })).toBeEnabled();
});

test('a drafted reset of the time zone schedules in the zone the tenant gets back', async ({ page }) => {
  // the tenant set New York over the pack's Paris; the draft drops the tenant's value
  const explain = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-explain.json', import.meta.url), 'utf8'));
  const tz = explain.items.find((x: { key: string }) => x.key === 'tenant.time_zone');
  Object.assign(tz, { value: 'America/New_York', source: 'tenant', levels: { ...tz.levels, tenant: 'America/New_York' } });
  await page.route('**/assets/settings-explain-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(explain)};` }));
  await seed(page, { 'tenant.time_zone': null });
  await open(page, FIXTURES, at('publish'), 1280);
  await later(page, 'Back to the pack zone');
  await expect(page.getByLabel('Publish at')).toHaveAccessibleName('Publish at (Europe/Paris)');
});

test('around a clock change: the offset of that moment, and a skipped time refused', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  await later(page, 'Spring');
  const publish = page.getByRole('button', { name: 'Publish version 8' });
  // Paris moves from +01:00 to +02:00 at 02:00 on 29 March 2026: 02:30 does not exist that day
  await page.getByLabel('Publish at').fill('2026-03-29T02:30');
  await expect(page.getByRole('alert').filter({ hasText: 'does not exist in Europe/Paris' })).toBeVisible();
  await expect(publish).toBeDisabled();
  await page.getByLabel('Publish at').fill('2026-03-29T01:30');
  await publish.click();
  await expect(page.locator('[data-version="8"] [data-at]')).toHaveAttribute('data-at', '2026-03-29T01:30:00+01:00');
});

for (const [zone, local, first] of [
  ['Europe/Paris', '2026-10-25T02:30', '2026-10-25T02:30:00+02:00'],
  ['America/New_York', '2026-11-01T01:30', '2026-11-01T01:30:00-04:00'],
] as const) {
  test(`a wall time ${zone} has twice is its first occurrence, and the banner names the offset`, async ({ page }) => {
    // the autumn clock change repeats this hour: the first pass is still summer time
    await seed(page, { 'tenant.time_zone': zone });
    await open(page, FIXTURES, at('publish'), 1280);
    await page.getByRole('textbox', { name: /^Reason/ }).fill('Autumn');
    await page.getByRole('radio', { name: 'At a set time' }).check();
    await page.getByLabel('Publish at').fill(local);
    await page.getByRole('button', { name: 'Publish version 8' }).click();
    await expect(page.locator('[data-version="8"] [data-at]')).toHaveAttribute('data-at', first);
    await expect(page.getByRole('status')).toContainText(`${zone} (UTC${first.slice(19)})`);
    await expect(page.locator('[data-version="8"] [data-at]')).toContainText(`${zone} (UTC${first.slice(19)})`);
  });
}

test('product build: after a direct change the newest publish stays live and the next publish is numbered after the settings version', async ({ page }) => {
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 2, items: [
      { version: 1, reason: 'First', published_by: 'u-1', published_at: '2026-12-19T10:00:00Z', restored_from: null, overlay: { 'occurrence.join_window_minutes': 20 } },
    ] } }));
  await open(page, LIVE, at('publish'), 1280);
  const v1 = page.locator('.history [data-version="1"]');
  await expect(v1.locator('.chip.status-live')).toBeVisible();
  await expect(v1.getByRole('button', { name: /^Restore/ })).toHaveCount(0);
  await expect(page.getByRole('button', { name: /^Publish version/ })).toHaveText('Publish version 3');
});

test('a version that only replaced a secret reads no visible change, never "0 changes"', async ({ page }) => {
  const secret = { secret: true };
  const body = { version: 2, items: [
    { version: 2, reason: 'New video key', published_by: 'u-1', published_at: '2026-12-20T10:00:00Z', restored_from: null, overlay: { 'integrations.video_api_key': secret } },
    { version: 1, reason: 'First', published_by: 'u-1', published_at: '2026-12-19T10:00:00Z', restored_from: null, overlay: { 'integrations.video_api_key': secret } },
  ] };
  await page.route('**/assets/config-versions-*.js', (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(body)};` }));
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('.history [data-version="2"] .what')).toHaveText('No visible change · reason: New video key');
});
