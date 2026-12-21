import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const SETTINGS = `#/tenant/${T1}/settings`;
const card = (page: Page, key: string) => page.locator(`article[data-key="${key}"]`);

test('areas, one card per key with help, key name and the value chain', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const areas = page.getByRole('navigation', { name: 'Areas' });
  await expect(areas.getByRole('button')).toHaveText([/^Scheduling5$/, /^Calendar & time3$/, /^Messages4$/, /^Matching2$/, /^Reports1$/, /^Bulk & limits1$/, /^Integrations1$/]);
  await expect(page.locator('article.setting')).toHaveCount(5);
  const c = card(page, 'occurrence.join_window_minutes');
  await expect(c.getByRole('heading')).toHaveText('Join window');
  await expect(c).toContainText('How many minutes early');
  await expect(c.locator('code')).toHaveText('occurrence.join_window_minutes');
  await expect(c.getByRole('list', { name: 'Where the value comes from' }).getByRole('listitem')).toHaveText(['Platform 10', 'Pack 10', 'Tenant 15']);
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Tenant 15');
  // inherited: the pack level is the active one, the tenant inherits
  const late = card(page, 'occurrence.late_alert_minutes');
  await expect(late.locator('.chain [aria-current="true"]')).toHaveText('Pack 5');
  await expect(late.locator('.chain li').last()).toHaveText('Tenant inherits');
  await expect(card(page, 'series.retro_edit_days')).toContainText('2 org units set their own value');
  await expect(card(page, 'series.max_occurrences')).toContainText('1 – 200 (platform ceiling)');
});

test('search spans every area; "only changed from pack" keeps keys with a tenant value', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await page.getByRole('searchbox', { name: 'Search settings' }).fill('quiet');
  await expect(page.locator('article.setting')).toHaveCount(2);
  await page.getByRole('searchbox').fill('');
  await page.getByRole('button', { name: 'Only changed from pack' }).click();
  await expect(page.getByRole('button', { name: 'Only changed from pack' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('article.setting')).toHaveCount(2);
  await expect(page.locator('article.setting h3')).toHaveText(['Join window', 'Longest series']);
  await page.getByRole('searchbox').fill('nothing like this');
  await expect(page.getByText('No setting matches.')).toBeVisible();
});

test('controls by type: number with range, select of allowed values, time, list, secret hidden', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const n = card(page, 'occurrence.late_alert_minutes').getByRole('spinbutton', { name: 'Late alert after' });
  await expect(n).toHaveAttribute('min', '0');
  await expect(n).toHaveAttribute('max', '120');
  await expect(card(page, 'series.closed_day_policy').getByRole('combobox').locator('option')).toHaveText(['skip', 'allow']);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Messages/ }).click();
  await expect(card(page, 'messaging.quiet_hours_start').locator('input[type="time"]')).toHaveValue('20:00');
  await expect(card(page, 'messaging.test_recipients').getByRole('list', { name: 'Test recipients' })).toContainText('admin@example.test');
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Integrations/ }).click();
  const secret = card(page, 'integrations.video_api_key');
  await expect(secret).toContainText('Hidden');
  await expect(secret.locator('input, select, .chain')).toHaveCount(0);
});

test('an edit goes to the draft: badge, counter, chain; out of range is refused; reset drops it', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  const counter = page.getByTestId('draft-counter');
  await expect(counter).toHaveText('No changes in draft');
  const c = card(page, 'occurrence.late_alert_minutes');
  const n = c.getByRole('spinbutton');
  await n.fill('500');
  await expect(c.getByRole('alert')).toHaveText('Must be a whole number from 0 to 120');
  await expect(counter).toHaveText('No changes in draft');
  await n.fill('12');
  await expect(c.getByText('Draft', { exact: true })).toBeVisible();
  await expect(counter).toHaveText('1 change in draft · Review');
  await expect(counter).toHaveAttribute('href', `#/tenant/${T1}/publish`);
  await expect(c.locator('.chain [aria-current="true"]')).toHaveText('Tenant 12');
  await c.getByRole('button', { name: 'Reset to pack value' }).click();
  await expect(counter).toHaveText('No changes in draft');
  await expect(c.getByText('Draft', { exact: true })).toHaveCount(0);
  // a live tenant value reset: removing it is itself a draft change
  const j = card(page, 'occurrence.join_window_minutes');
  await j.getByRole('button', { name: 'Reset to pack value' }).click();
  await expect(j.locator('.chain [aria-current="true"]')).toHaveText('Pack 10');
  await expect(counter).toHaveText('1 change in draft · Review');
  // the draft is kept for the tab
  await page.reload();
  await expect(page.getByTestId('draft-counter')).toHaveText('1 change in draft · Review');
});

test('a key the role cannot change is read only', async ({ page }) => {
  await open(page, FIXTURES, SETTINGS, 1280);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Bulk/ }).click();
  const c = card(page, 'bulk.max_items');
  await expect(c.getByRole('spinbutton')).toBeDisabled();
  await expect(c).toContainText('Your role cannot change this');
});

test('product build: settings not connected, no fixture value shown', async ({ page }) => {
  await open(page, LIVE, SETTINGS, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/settings/explain');
  await expect(page.locator('article.setting')).toHaveCount(0);
  await expect(page.getByText('Join window')).toHaveCount(0);
});

for (const width of WIDTHS)
  test(`settings at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, SETTINGS, width);
    await expect(page.locator('article.setting').first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
    await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Calendar/ }).click();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
