import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
// opened by the platform team, whose view has the agency card (read from the agency list)
const at = (tenant = T1) => `#/platform/agencies/${tenant}/home`;
const seed = (page: Page, draft: Record<string, unknown>) =>
  page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), draft);
const card = (page: Page, id: string) => page.locator(`[data-card="${id}"]`);
const fixture = (name: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${name}.json`, import.meta.url), 'utf8'));
/** Serve a fixture chunk of the fixtures build with other data. */
const serve = (page: Page, name: string, data: unknown) =>
  page.route(`**/assets/${name}-*.js`, (r) => r.fulfill({ contentType: 'text/javascript', body: `export default ${JSON.stringify(data)};` }));

test('each card sums up what its page reads and links to it', async ({ page }) => {
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'home')).toContainText('Example Tutoring North');
  await expect(card(page, 'home').locator('.chip')).toHaveText('Live');
  await expect(card(page, 'publish')).toContainText('No changes waiting in settings, look, modules or messages');
  await expect(card(page, 'publish')).toContainText('Live: version 7, published Dec 21, 2026, 2:48 PM Europe/Paris');
  // counted from the fixtures: 6 of the 17 settings have a tenant value, 1 of the 64 texts is the tenant's
  await expect(card(page, 'settings')).toHaveText(/6 of 17 settings set for your agency/);
  await expect(card(page, 'modules')).toContainText('4 of 4 modules on');
  await expect(card(page, 'modules')).toContainText('1 of 6 automations paused');
  await expect(card(page, 'messages')).toContainText('1 of 64 texts changed for your agency');
  await expect(card(page, 'home').getByRole('link')).toHaveCount(0);
  for (const [id, label, href] of [
    ['settings', 'Settings', 'settings'],
    ['modules', 'Modules & automations', 'modules'],
    ['messages', 'Messages', 'messages'],
    ['publish', 'Changes', 'publish'],
  ]) {
    await expect(card(page, id).getByRole('link', { name: label })).toHaveAttribute('href', `#/platform/agencies/${T1}/${href}`);
  }
});

test('the changes card counts the draft and names the live version', async ({ page }) => {
  await seed(page, { 'series.max_occurrences': 100, 'modules.enabled': ['core'] });
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'publish').locator('[data-pending]')).toHaveText('2 changes not live yet');
  await expect(card(page, 'publish')).toContainText('Live: version 7');
});

test('modules on are the tenant\'s own list when it has one, else the pack\'s', async ({ page }) => {
  const modules = fixture('config-modules');
  modules.enabled.tenant = [modules.modules[0].id];
  await serve(page, 'config-modules', modules);
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'modules')).toContainText('1 of 4 modules on');
});

test('times read in the tenant\'s zone setting, else UTC, as on Publish', async ({ page }) => {
  const explain = fixture('settings-explain');
  explain.items.find((x: { key: string }) => x.key === 'tenant.time_zone').value = 'America/New_York';
  await serve(page, 'settings-explain', explain);
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'publish')).toContainText('published Dec 21, 2026, 8:48 AM America/New_York');
});

test('with the settings unreadable, times read in UTC and say so: the agency list names no zone', async ({ page }) => {
  await page.route('**/assets/settings-explain-*.js', (r) => r.abort());
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'publish')).toContainText('published Dec 21, 2026, 1:48 PM UTC');
});

test("the agency card: its state, environment and where its data lives, as the agency list gives them", async ({ page }) => {
  await open(page, FIXTURES, at('00000000-0000-4000-8000-00000000a003'), 1280);
  await expect(card(page, 'home')).toContainText('Example Learning West');
  await expect(card(page, 'home').locator('.chip.status-suspended')).toHaveText('Suspended since Dec 20, 2026');
  await expect(card(page, 'home')).toContainText('Production · Shared database');
});

test('a source that fails says so on its own card; the other cards still show', async ({ page }) => {
  await page.route('**/assets/config-modules-*.js', (r) => r.abort());
  await open(page, FIXTURES, at(), 1280);
  await expect(card(page, 'modules').getByRole('alert')).toContainText('Could not load');
  await expect(card(page, 'settings')).toContainText('6 of 17 settings set for your agency');
  await expect(card(page, 'messages')).toContainText('1 of 64 texts changed for your agency');
});

test('a tenant the list does not name is shown by id, never with an invented name', async ({ page }) => {
  await open(page, FIXTURES, at('00000000-0000-4000-8000-00000000ffff'), 1280);
  await expect(card(page, 'home')).toHaveText(/The agency list does not name 00000000-0000-4000-8000-00000000ffff\./);
});

test('product build: the live settings and messages endpoints are summed up, every other card is not connected', async ({ page }) => {
  const explain = fixture('settings-explain');
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: explain }));
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: fixture('platform-tenants') }));
  await page.route('**/v1/config/messages**', (r) => r.fulfill({ json: fixture('config-messages') }));
  await open(page, LIVE, at(), 1280);
  await expect(card(page, 'settings')).toContainText('6 of 17 settings set for your agency');
  await expect(card(page, 'messages')).toContainText('1 of 64 texts changed for your agency');
  await expect(card(page, 'home')).toContainText('Example Tutoring North');
  await expect(card(page, 'home')).toContainText('Production · Shared database');
  for (const [id, endpoint] of [
    ['modules', '/v1/config/modules'],
  ]) {
    await expect(card(page, id).locator('[data-state="not-connected"]')).toContainText(endpoint);
    await expect(card(page, id)).not.toContainText(/\d+ of \d+/);
  }
  // no draft endpoint, no version history: no count and no version number
  await expect(card(page, 'publish')).toContainText('GET /v1/settings/draft');
  await expect(card(page, 'publish')).not.toContainText(/version \d/);
});

for (const width of WIDTHS) {
  test(`overview at ${width}px has no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, at(), width);
    await expect(card(page, 'messages')).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
}

test('product build: after a direct change the settings version is above the newest publish; home still names the live one', async ({ page }) => {
  // publish (version 1), then a PATCH: the settings version is 2, the newest published version still 1
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { version: 2, items: [
      { version: 1, reason: 'First', published_by: 'u-1', published_at: '2026-12-19T10:00:00Z', restored_from: null, overlay: { 'occurrence.join_window_minutes': 20 } },
    ] } }));
  await open(page, LIVE, at(), 1280);
  await expect(card(page, 'publish')).toContainText('Live: version 1, published');
  await expect(card(page, 'publish')).not.toContainText('Nothing published yet');
});
