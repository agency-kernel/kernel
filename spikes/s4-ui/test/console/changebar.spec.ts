import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = (page: string) => `#/agency/${T1}/${page}`;
const seed = (page: Page, draft: Record<string, unknown>) =>
  page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), draft);
const bar = (page: Page) => page.locator('.change-bar');
// the pages that edit the agency's draft, and those beside them; Screens and Terminology keep their own draft and count
const AGENCY_PAGES = ['home', 'settings', 'theme', 'modules', 'messages', 'connections'];

test('one bar on every agency page: the same count of changes not live yet, and Review and publish', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20, 'brand.palette': { set: { 'ref.color.primary.600': '#7a2a10' } } });
  await open(page, FIXTURES, at('home'), 1280);
  for (const p of AGENCY_PAGES) {
    await page.evaluate((h) => (location.hash = h), at(p));
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(bar(page), p).toHaveText(/^2 changes not live yet\s*Review and publish$/);
  }
  // a change made on one page counts on the next
  await page.evaluate((h) => (location.hash = h), at('settings'));
  await page.locator('nav.areas').getByRole('button', { name: /^Sessions/ }).click();
  await page.locator('article[data-key="occurrence.late_alert_minutes"]').getByRole('spinbutton').fill('9');
  await expect(bar(page)).toContainText('3 changes not live yet');
  await page.evaluate((h) => (location.hash = h), at('modules'));
  await expect(bar(page)).toContainText('3 changes not live yet');
  await bar(page).getByRole('link', { name: 'Review and publish' }).click();
  await expect(page).toHaveURL(new RegExp(`#/agency/${T1}/publish$`));
  await expect(page.getByRole('heading', { name: 'Not live yet · 3 changes' })).toBeVisible();
  // the review page is where the bar leads: it does not show there
  await expect(bar(page)).toHaveCount(0);
});

test('no bar on Screens and Terminology: they keep their own draft, which the bar does not count', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('screens'), 1280);
  for (const p of ['screens', 'terminology']) {
    await page.evaluate((h) => (location.hash = h), at(p));
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(bar(page), p).toHaveCount(0);
  }
});

test('a publish planned for later: the bar never says everything is live', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Tonight');
  await page.getByRole('radio', { name: 'At a set time' }).check();
  await page.getByLabel('Publish at').fill('2026-12-21T22:00');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await page.evaluate((h) => (location.hash = h), at('settings'));
  await expect(bar(page)).toHaveText('No changes waiting in settings, look, modules or messages');
  await expect(bar(page)).not.toContainText(/live/i);
});

test('a change left out stays left out on the way back to the review page', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20, 'series.max_occurrences': 100 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('button', { name: /^Leave out Longest series/ }).click();
  await page.evaluate((h) => (location.hash = h), at('settings'));
  // kept with the draft in the tab, not only in the page: a reload keeps it
  await page.reload();
  await bar(page).getByRole('link', { name: 'Review and publish' }).click();
  await expect(page.locator('tr[data-key]')).toHaveCount(1);
  await expect(page.locator('.left-out')).toContainText('1 change left out');
});

test('a change undone takes its left-out mark with it: a new change to the same setting is listed', async ({ page }) => {
  await seed(page, { 'occurrence.late_alert_minutes': 9, 'series.max_occurrences': 100 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('button', { name: /^Leave out Late alert after/ }).click();
  await page.evaluate((h) => (location.hash = h), at('settings'));
  await page.locator('nav.areas').getByRole('button', { name: /^Sessions/ }).click();
  const late = page.locator('article[data-key="occurrence.late_alert_minutes"]');
  await late.locator('details.more > summary').click();
  await late.getByRole('button', { name: 'Back to the built-in value' }).click();
  await late.getByRole('spinbutton').fill('12');
  await bar(page).getByRole('link', { name: 'Review and publish' }).click();
  await expect(page.locator('tr[data-key="occurrence.late_alert_minutes"]')).toHaveCount(1);
  await expect(page.locator('.left-out')).toHaveCount(0);
});

test('one change reads in the singular, in French too', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, at('settings'), 1280);
  await expect(bar(page)).toHaveText(/^1 change not live yet\s*Review and publish$/);
  await open(page, FIXTURES, at('settings'), 1280, '?locale=fr');
  await expect(bar(page)).toHaveText(/^1 modification pas encore en ligne\s*Vérifier et publier$/);
});

test('none: no changes wait in what it counts, with nothing to review', async ({ page }) => {
  await open(page, FIXTURES, at('settings'), 1280);
  await expect(bar(page)).toHaveText('No changes waiting in settings, look, modules or messages');
  await expect(bar(page).getByRole('link')).toHaveCount(0);
});

test('the platform team sees the same bar in an agency, leading to its review page', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20 });
  await open(page, FIXTURES, `#/platform/agencies/${T1}/settings`, 1280);
  await bar(page).getByRole('link', { name: 'Review and publish' }).click();
  await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${T1}/publish$`));
  await page.goto(`${FIXTURES}#/platform/agencies`);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
});

test('product build: no count it cannot know, the draft endpoint named', async ({ page }) => {
  await open(page, LIVE, at('settings'), 1280);
  await expect(bar(page)).toHaveAttribute('data-bar', 'not-connected');
  await expect(bar(page)).toContainText('GET /v1/settings/draft');
  await expect(bar(page)).not.toContainText(/\d+ changes?/);
  await expect(bar(page).getByRole('link')).toHaveCount(0);
});

test('Leave out keeps a change for later: Put back returns it, and publishing leaves it in the draft', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20, 'series.max_occurrences': 100 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('button', { name: 'Leave out Longest series' }).click();
  await expect(page.locator('tr[data-key]')).toHaveCount(1);
  await page.getByRole('button', { name: 'Put back' }).click();
  await expect(page.locator('tr[data-key]')).toHaveCount(2);
  await page.getByRole('button', { name: 'Leave out Longest series' }).click();
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Families asked for more time to join');
  await page.getByRole('button', { name: 'Publish version 8' }).click();
  await expect(page.locator('[data-version="8"]')).toContainText('1 change ·');
  // what was left out is the next draft
  await expect(page.locator('tr[data-key]')).toHaveAttribute('data-key', 'series.max_occurrences');
  const stored = await page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? '{}'), `console.draft.${T1}`);
  expect(stored).toEqual({ 'series.max_occurrences': 100 });
});

test('a left-out change is not checked: an out-of-range one no longer blocks the rest', async ({ page }) => {
  await seed(page, { 'occurrence.join_window_minutes': 20, 'series.max_occurrences': 500 });
  await open(page, FIXTURES, at('publish'), 1280);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('More time');
  const publish = page.getByRole('button', { name: 'Publish version 8' });
  await expect(publish).toBeDisabled();
  await page.getByRole('button', { name: 'Leave out Longest series' }).click();
  await expect(page.locator('[data-check][data-ok="false"]')).toHaveCount(0);
  await expect(publish).toBeEnabled();
});

test('big changes are marked: a high-impact setting and a module turned off', async ({ page }) => {
  await seed(page, { 'tenant.time_zone': 'America/New_York', 'occurrence.join_window_minutes': 20, 'modules.enabled': ['scheduling', 'roster', 'reporting'] });
  await open(page, FIXTURES, at('publish'), 1280);
  const big = page.locator('tr.big');
  await expect(big).toHaveCount(2);
  await expect(page.locator('tr[data-key="tenant.time_zone"] .tag.big')).toHaveText('Big change');
  await expect(page.locator('tr[data-key="modules.enabled"] .tag.big')).toHaveText('Big change');
  await expect(page.locator('tr[data-key="occurrence.join_window_minutes"] .tag')).toHaveCount(0);
});
