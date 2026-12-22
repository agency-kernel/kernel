import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = (page: string) => `#/tenant/${T1}/${page}`;
const seed = (page: Page, draft: Record<string, unknown>) =>
  page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), draft);

test('the draft as a diff: now → after for settings, theme, messages and modules; drop one', async ({ page }) => {
  await seed(page, {
    'occurrence.join_window_minutes': 20,
    'matching.proposals_max': null,
    'theme:ref.color.primary.600': '#7a2a10',
    'message:message.occurrence.moved:sms:en': 'Moved: {title}',
    'automations.paused': ['session_moved'],
  });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.getByRole('heading', { name: 'Draft · 5 changes' })).toBeVisible();
  const row = (k: string) => page.locator(`tr[data-key="${k}"]`);
  await expect(row('occurrence.join_window_minutes').locator('td.val')).toHaveText(['15', '20']);
  await expect(row('matching.proposals_max').locator('td.val')).toHaveText(['3', 'Inherited value (4)']);
  await expect(row('theme:ref.color.primary.600').locator('td.val')).toHaveText(['#9c3a1a', '#7a2a10']);
  await expect(row('message:message.occurrence.moved:sms:en').locator('td.val')).toHaveText(['Pack wording', 'New wording']);
  await expect(row('automations.paused').locator('td.val')).toHaveText(['—', 'session_moved']);
  await row('matching.proposals_max').getByRole('button', { name: 'Drop Proposals shown' }).click();
  await expect(page.getByRole('heading', { name: 'Draft · 4 changes' })).toBeVisible();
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
  await expect(page.locator('[data-version="8"]')).toContainText('1 changes · reason: Families asked for more time to join');
  await expect(page.getByRole('heading', { name: 'Draft · 0 changes' })).toBeVisible();
  await page.getByRole('status').getByRole('button', { name: 'Restore version 7' }).click();
  await expect(page.locator('[data-version="9"]')).toContainText('Restore of version 7');
  await expect(page.locator('[data-version="9"]')).toContainText('Live');
});

test('a failing check blocks publish: theme contrast', async ({ page }) => {
  await seed(page, { 'theme:ref.color.neutral.900': '#fff0e0' });
  await open(page, FIXTURES, at('publish'), 1280);
  await expect(page.locator('[data-check="contrast"]')).toHaveAttribute('data-ok', 'false');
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
  await expect(page.getByRole('status')).toContainText('Version 8 is scheduled for 2026-12-21T22:00.');
  await expect(page.locator('[data-version="7"]')).toContainText('Live');
});

test('the settings draft counter leads here', async ({ page }) => {
  await open(page, FIXTURES, at('settings'), 1280);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Sessions/ }).click();
  await page.locator('article[data-key="occurrence.late_alert_minutes"]').getByRole('spinbutton').fill('9');
  await page.getByTestId('draft-counter').click();
  await expect(page.locator('tr[data-key="occurrence.late_alert_minutes"] td.val')).toHaveText(['5', '9']);
});

test('product build: publish not connected', async ({ page }) => {
  await open(page, LIVE, at('publish'), 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/config/versions');
});

for (const width of WIDTHS)
  test(`publish at ${width} px: no sideways scroll`, async ({ page }) => {
    await seed(page, { 'occurrence.join_window_minutes': 20, 'message:message.occurrence.moved:sms:en': 'Moved: {title}' });
    await open(page, FIXTURES, at('publish'), width);
    await expect(page.getByRole('table')).toBeVisible();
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
