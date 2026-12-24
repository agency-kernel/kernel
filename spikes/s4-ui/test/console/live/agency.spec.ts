// An agency's console against the real server, no fixture (seed.json: two publishes, then a direct change).
// Tests in this file run in order; the last one publishes, so the ones before it read the seeded history.
import { expect, test, type Page } from '@playwright/test';
import { apiLog, as, seeded } from './seeded.ts';

const main = (page: Page) => page.locator('main');
const loaded = (page: Page) => expect(page.getByRole('status')).toHaveCount(0, { timeout: 15_000 });

test('the admin: home names the published version still live after a direct change, and the settings the server counts', async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/agency/{agency}/home');
  await loaded(page);
  // the PATCH moved the settings version to 3; the live one is the last published, 2
  await expect(main(page)).toContainText(/Live: version 2, published /);
  await expect(main(page)).toContainText(/\d+ of \d+ settings set for your agency/);
  // the draft endpoint is on main, the console does not read it yet: said so, not "not available"
  await expect(main(page).locator('[data-state="not-wired"]')).toHaveText('Not connected: this console does not read GET /v1/settings/draft yet.');
  expect(log).toEqual(expect.arrayContaining(['GET /v1/settings/explain 200', 'GET /v1/settings/versions 200']));
});

test('the admin: the settings page shows the value the server holds, read only', async ({ page }) => {
  await as(page, 'admin', '#/agency/{agency}/settings');
  await loaded(page);
  const week = page.locator('[data-key="tenant.week_starts_on"]');
  await expect(week.locator('select')).toHaveValue('monday');
  await expect(week.locator('select')).toBeDisabled();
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

test('in French, from the server too', async ({ page }) => {
  await as(page, 'admin', '#/agency/{agency}/home', '?locale=fr');
  await loaded(page);
  await expect(main(page)).toContainText(/En ligne : version 2, publiée le /);
});

test('a manager sees the settings, read only', async ({ page }) => {
  await as(page, 'manager', '#/agency/{agency}/settings');
  await loaded(page);
  await expect(page.locator('[data-key="tenant.week_starts_on"] select')).toHaveValue('monday');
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

test('the next publish gets the number the review page shows', async ({ page, request }) => {
  await as(page, 'admin', '#/agency/{agency}/publish');
  await loaded(page);
  const shown = Number((await page.getByRole('button', { name: /^Publish version \d+$/ }).innerText()).match(/\d+/)![0]);
  // publish through the API as the admin, from the settings version the server holds
  const a = seeded();
  const h = { authorization: `Bearer ${a.tokens.admin}`, 'x-tenant': a.tenant };
  const now = await (await request.get('/v1/settings/versions', { headers: h })).json();
  expect((await request.put('/v1/settings/draft', { headers: h, data: { base_version: now.version, changes: { 'tenant.week_starts_on': 'sunday' } } })).ok()).toBe(true);
  const made = await request.post('/v1/settings/draft/publish', { headers: h, data: { reason: 'From the walk' } });
  expect(made.ok()).toBe(true);
  const after = await (await request.get('/v1/settings/versions', { headers: h })).json();
  expect(after.items[0].version).toBe(shown);
});
