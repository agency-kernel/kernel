// An agency's console against the real server, no fixture (seed.json: two publishes, then a direct change).
// Tests in this file run in order and share the server: the admin drafts, the coordinator reads that draft, the admin
// publishes and restores it from the review page; the next ones publish behind the page's back, and the last one
// publishes a colour from the Theme page.
import { expect, test, type Page } from '@playwright/test';
import { apiLog, as, seeded } from './seeded.ts';

const main = (page: Page) => page.locator('main');
const bar = (page: Page) => page.getByTestId('draft-counter');
const api = () => {
  const a = seeded();
  return { authorization: `Bearer ${a.tokens.admin}`, 'x-tenant': a.tenant };
};
const loaded = (page: Page) => expect(page.getByRole('status')).toHaveCount(0, { timeout: 15_000 });

test('the admin: home names the published version still live after a direct change, and the settings the server counts', async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/home');
  await loaded(page);
  // the PATCH moved the settings version to 3; the live one is the last published, 2
  await expect(main(page)).toContainText(/Live: version 2, published /);
  await expect(main(page)).toContainText(/\d+ of \d+ settings set for your agency/);
  // the server's draft, empty after the seed
  await expect(main(page).locator('[data-pending="0"]')).toHaveText('No changes waiting in settings, look, modules or messages');
  await expect(bar(page)).toHaveAttribute('data-count', '0');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/settings/explain 200', 'GET /v1/settings/versions 200', 'GET /v1/settings/draft 200']));
});

test('the admin: a change is saved in the server\'s draft, and is still there after a reload', async ({ page, request }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/settings');
  await loaded(page);
  const week = page.locator('[data-key="tenant.week_starts_on"] select');
  await expect(week).toHaveValue('monday');
  const saved = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await week.selectOption('sunday');
  expect((await saved).status()).toBe(200);
  await expect(bar(page)).toHaveAttribute('data-count', '1');
  // not in this tab only: the server holds it, on the settings version it was based on
  const draft = await (await request.get('/v1/settings/draft', { headers: api() })).json();
  expect(draft.draft).toEqual({ base_version: 3, changes: { 'tenant.week_starts_on': 'sunday' } });
  await page.evaluate(() => sessionStorage.clear());
  await as(page, 'admin', '#/agency/{agency}/settings');
  await page.reload();
  await loaded(page);
  await expect(week).toHaveValue('sunday');
  await expect(bar(page)).toHaveAttribute('data-count', '1');
  expect(log).toContain('PUT /v1/settings/draft 200');
});

test('the admin: the review page lists what was published, newest first, with the reasons given', async ({ page }) => {
  await as(page, 'admin', '#/agency/{agency}/publish');
  await loaded(page);
  const history = page.locator('[data-version]');
  await expect(history).toHaveCount(2);
  await expect(history.nth(0)).toContainText('Version 2');
  await expect(history.nth(0)).toContainText('1 change · reason: Weekend classes');
  await expect(history.nth(0)).toContainText('Live');
  await expect(history.nth(1)).toContainText('reason: Weeks start on Sunday');
});

test("the admin: below it, the agency's own log from GET /v1/audit says who changed what", async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/publish');
  await loaded(page);
  const box = page.locator('[data-section="agency-activity"]');
  // the seed's direct change (PATCH /v1/settings) is in the log, newest first
  await expect(box.locator('tr[data-audit]').first()).toContainText('Changed a setting');
  await expect(box.locator('tr[data-audit]').first().locator('details.support').first()).toContainText('tenant.week_starts_on');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/audit 200']));
});

test('platform support: the manager over the whole agency reads the grants from the real server', async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/support');
  await expect(page.locator('[data-section="agency-support"]')).toContainText('Nobody from the platform has asked to see your records.');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/support-grants 200']));
});

for (const who of ['coordinator', 'tutor'] as const)
  test(`platform support: a ${who} is refused by the real server, and sees why`, async ({ page }) => {
    const log = apiLog(page);
    await as(page, who, '#/agency/{agency}/support');
    await expect(main(page).getByRole('alert').last()).toHaveText("Your role can't see this.");
    await expect(page.locator('[data-section="agency-support"]')).toHaveCount(0);
    expect(log).toEqual(expect.arrayContaining(['GET /v1/support-grants 403']));
  });

test('the admin: connections from the real server, each kind and each key, and a key it cannot store says so', async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/connections');
  await expect(page.locator('tr[data-kind="email"]')).toContainText('Email');
  await expect(page.locator('tr[data-kind="email"]')).toContainText('No provider on offer yet');
  const key = page.locator('li[data-key="ai.simulator_key"]');
  await expect(key.locator('.chip')).toHaveText('Not set');
  await key.getByLabel('Enter the key').fill('probe');
  // with a reason: the server reads the body before it refuses, so a field it did not take would be said instead
  await page.getByLabel('Why you make the next change (optional). Do not mention anyone.').fill('Probe from the live suite');
  await key.getByRole('button', { name: 'Save the key' }).click();
  await expect(key.getByRole('alert')).toHaveText('Keys cannot be stored on this platform yet.');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/settings/connections 200', 'GET /v1/settings/secrets 200']));
});

test('in French, from the server too', async ({ page }) => {
  await as(page, 'admin', '#/agency/{agency}/home', '?locale=fr');
  await loaded(page);
  await expect(main(page)).toContainText(/En ligne : version 2, publiée le /);
});

test('a coordinator sees the admin\'s draft but cannot change it, nor publish it', async ({ page }) => {
  await as(page, 'coordinator', '#/agency/{agency}/settings');
  await loaded(page);
  const week = page.locator('[data-key="tenant.week_starts_on"] select');
  await expect(week).toHaveValue('sunday');
  await expect(week).toBeDisabled();
  await expect(bar(page)).toHaveAttribute('data-count', '1');
  await as(page, 'coordinator', '#/agency/{agency}/publish');
  await loaded(page);
  await page.getByRole('textbox', { name: /reason/i }).fill('Not mine to publish');
  await page.getByRole('button', { name: /^Publish version \d+$/ }).click();
  await expect(main(page).locator('[data-state="publish-failed"]')).toHaveText("Not published: Your role can't change this.");
  // still the admin's draft, nothing published
  await expect(page.locator('[data-version]')).toHaveCount(2);
});

test('a tutor: every page the server refuses says so in plain words, never a bare status or a blank page', async ({ page }) => {
  for (const p of ['home', 'settings', 'publish']) {
    await as(page, 'tutor', `#/agency/{agency}/${p}`);
    await page.reload();
    await loaded(page);
    const alerts = main(page).getByRole('alert');
    await expect(alerts.first()).toBeVisible();
    for (const a of await alerts.all()) await expect(a).toHaveText("Your role can't see this.");
    await expect(main(page)).not.toContainText('403');
    await expect(page.locator('[data-key], [data-version]')).toHaveCount(0);
  }
});

test('the screens and terminology pages read the agency overlay from the server', async ({ page }) => {
  for (const p of ['screens', 'terminology']) {
    const log = apiLog(page);
    await as(page, 'admin', `#/agency/{agency}/${p}`);
    await page.reload();
    await expect(main(page)).toContainText('Everything is live');
    expect(log).toContain('GET /v1/screen-overlays 200');
  }
});

test('the admin publishes the draft from the review page, then restores the version before it', async ({ page, request }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/publish');
  await loaded(page);
  await page.getByRole('textbox', { name: /reason/i }).fill('Weeks start on Sunday again');
  // one counter for publishes and direct changes: the seed's PATCH took 3
  await page.getByRole('button', { name: 'Publish version 4' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Version 4 is live' })).toBeVisible();
  const history = page.locator('[data-version]');
  await expect(history).toHaveCount(3);
  await expect(history.nth(0)).toContainText('reason: Weeks start on Sunday again');
  await expect(history.nth(0)).toContainText('Live');
  await expect(page.getByRole('heading', { name: 'Not live yet · 0 changes' })).toBeVisible();
  expect((await (await request.get('/v1/settings/draft', { headers: api() })).json()).draft).toBeNull();
  // the banner's restore publishes what version 2 held, as version 5
  await page.getByRole('button', { name: 'Restore version 2' }).first().click();
  await expect(page.getByRole('status').filter({ hasText: 'Version 5 is live' })).toBeVisible();
  await expect(history).toHaveCount(4);
  await expect(history.nth(0)).toContainText('Live');
  expect(log).toEqual(expect.arrayContaining(['POST /v1/settings/draft/publish 200', 'POST /v1/settings/restore 200']));
  await as(page, 'admin', '#/agency/{agency}/settings');
  await page.reload();
  await loaded(page);
  await expect(page.locator('[data-key="tenant.week_starts_on"] select')).toHaveValue('saturday');
});

test('the next publish gets the number the review page shows', async ({ page, request }) => {
  await as(page, 'admin', '#/agency/{agency}/publish');
  await loaded(page);
  const shown = Number((await page.getByRole('button', { name: /^Publish version \d+$/ }).innerText()).match(/\d+/)![0]);
  // publish through the API as the admin, from the settings version the server holds
  const h = api();
  const now = await (await request.get('/v1/settings/versions', { headers: h })).json();
  expect((await request.put('/v1/settings/draft', { headers: h, data: { base_version: now.version, changes: { 'tenant.week_starts_on': 'sunday' } } })).ok()).toBe(true);
  const made = await request.post('/v1/settings/draft/publish', { headers: h, data: { reason: 'From the walk' } });
  expect(made.ok()).toBe(true);
  const after = await (await request.get('/v1/settings/versions', { headers: h })).json();
  expect(after.items[0].version).toBe(shown);
});

test('someone publishes behind the page: the next change says so and shows what is live', async ({ page, request }) => {
  await as(page, 'admin', '#/agency/{agency}/settings');
  await loaded(page);
  const week = page.locator('[data-key="tenant.week_starts_on"] select');
  const now = await (await request.get('/v1/settings/versions', { headers: api() })).json();
  expect((await request.put('/v1/settings/draft', { headers: api(), data: { base_version: now.version, changes: { 'tenant.week_starts_on': 'friday' } } })).ok()).toBe(true);
  expect((await request.post('/v1/settings/draft/publish', { headers: api(), data: { reason: 'Behind the page' } })).ok()).toBe(true);
  const saved = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await week.selectOption('tuesday');
  expect((await saved).status()).toBe(409);
  await expect(main(page).locator('[data-state="read-only"]')).toHaveText(
    "Changes can't be saved here: Someone published other changes meanwhile: the page now shows what is live. Make your change again.",
  );
  // nothing of the refused change is kept as if saved
  await expect(bar(page)).toHaveAttribute('data-count', '0');
});

test('the admin: a main colour on the Theme page is drafted, published and drawn back by the server', async ({ page, request }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/theme');
  await loaded(page);
  const main = page.getByLabel('Main colour');
  await expect(main).toBeEnabled();
  const saved = page.waitForResponse((r) => r.url().endsWith('/v1/settings/draft') && r.request().method() === 'PUT');
  await main.fill('#0f766e');
  // the server takes the palette the page mixes: every shade is one of its `colours`, checked as it saves
  expect((await saved).status(), 'THE SERVER REFUSES THE PALETTE THE PAGE MAKES').toBe(200);
  const drafted = (await (await request.get('/v1/settings/draft', { headers: api() })).json()).draft.changes['brand.palette'];
  expect(drafted.set['ref.color.primary.600']).toBe('#0f766e');
  await page.getByTestId('theme-publish').click();
  await loaded(page);
  await expect(page.locator('main')).toContainText('Main #0f766e');
  await page.getByRole('textbox', { name: /reason/i }).fill('Our own colour');
  await page.getByRole('button', { name: /^Publish version \d+$/ }).click();
  await expect(page.getByRole('status').filter({ hasText: /Version \d+ is live/ })).toBeVisible();
  // live: GET /v1/config/theme answers it as the agency's, and the page reads it back after a reload
  const theme = await (await request.get('/v1/config/theme', { headers: api() })).json();
  expect(theme.overlay.set).toEqual(drafted.set);
  await as(page, 'admin', '#/agency/{agency}/theme');
  await page.reload();
  await loaded(page);
  await expect(page.getByLabel('Main colour')).toHaveValue('#0f766e');
  await expect(page.getByTestId('theme-publish')).toHaveText('No theme changes');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/config/theme 200', 'PUT /v1/settings/draft 200', 'POST /v1/settings/draft/publish 200']));
});
