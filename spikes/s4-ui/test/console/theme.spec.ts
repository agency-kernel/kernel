import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const THEME = `#/agency/${T1}/theme`;

test('swatches edit the reference token behind each system colour, per scheme', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const primary = page.locator('[data-token="color.brand.primary"]');
  // the tenant overlay's value over the pack's
  await expect(primary).toContainText('ref.color.primary.600 · #9c3a1a');
  await expect(page.getByLabel('Background', { exact: true })).toHaveValue('#fffaf3');
  await page.getByRole('button', { name: 'Dark' }).click();
  await expect(page.getByRole('button', { name: 'Dark' })).toHaveAttribute('aria-pressed', 'true');
  // dark maps the background to another reference token
  await expect(page.locator('[data-token="color.surface.base"]')).toContainText('ref.color.neutral.950');
});

test('contrast recomputes live; a pair below AA blocks publish in either scheme', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const publish = page.getByTestId('theme-publish');
  await expect(publish).toHaveText('No theme changes');
  await expect(page.locator('.checks li[data-ok="false"]')).toHaveCount(0);
  // text as light as the background
  await page.getByLabel('Text', { exact: true }).fill('#fff0e0');
  await expect(page.locator('.checks li[data-ok="false"]').first()).toContainText('Too low');
  // a failing pair is shown, not folded away under Details
  await expect(page.locator('.checks li[data-ok="false"]').first()).toBeVisible();
  await expect(publish).toHaveText('Fix contrast to publish');
  await expect(publish).toHaveAttribute('aria-disabled', 'true');
  await expect(publish).not.toHaveAttribute('href');
  // the other scheme says it fails too when it does: dark reads other tokens, so it may pass; the publish stays blocked
  await page.getByLabel('Text', { exact: true }).fill('#2b211b');
  await expect(publish).toHaveText('No theme changes');
  await page.getByLabel('Primary', { exact: true }).fill('#7a2a10');
  await expect(publish).toHaveText('1 colour changes · Review');
  await expect(publish).toHaveAttribute('href', `#/agency/${T1}/publish`);
  await expect(page.locator('[data-token="color.brand.primary"]')).toContainText('Not live yet');
});

test('publish is gated by the compiler\'s own check: every declared scheme, clear grounds included', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const publish = page.getByTestId('theme-publish');
  await expect(page.getByRole('button', { name: 'High contrast' })).toBeVisible();
  // white text on primary turned bright green: readable in light and dark, too low in high contrast only
  await page.getByLabel('Text on primary', { exact: true }).fill('#5dfe03');
  await expect(page.locator('.checks li[data-ok="false"]')).toHaveCount(0);
  await expect(page.locator('.checks [role="alert"]')).toHaveText('High contrast: some pairs are too low');
  await expect(publish).toHaveText('Fix contrast to publish');
  await expect(publish).not.toHaveAttribute('href');
  await page.getByRole('button', { name: 'High contrast' }).click();
  await expect(page.locator('.checks li[data-ok="false"]').first()).toContainText('color.surface.raised');
});

test('the preview draws the web app\'s own blocks with the edited theme', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const frame = page.frameLocator('[data-testid="theme-preview"]');
  await expect(frame.getByRole('heading', { name: 'This week' })).toBeVisible();
  await expect(frame.locator('.app[data-scheme="light"]')).toHaveCount(1);
  const bg = () => frame.locator('html').evaluate((h) => getComputedStyle(h).getPropertyValue('--color-surface-base').trim());
  expect(await bg()).toBe('#fffaf3');
  await page.getByLabel('Background', { exact: true }).fill('#ffffff');
  await expect.poll(bg).toBe('#ffffff');
  await page.getByRole('button', { name: 'Dark' }).click();
  await expect(frame.locator('.app[data-scheme="dark"]')).toHaveCount(1);
});

test('back to pack theme removes the tenant overlay in the draft', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await page.getByRole('button', { name: 'Back to the standard look' }).click();
  await expect(page.locator('[data-token="color.brand.primary"]')).toContainText('#b4441f');
  await expect(page.getByTestId('theme-publish')).toHaveText('1 colour changes · Review');
});

test('product build: theme not connected', async ({ page }) => {
  await open(page, LIVE, THEME, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/config/theme');
  await expect(page.getByTestId('theme-preview')).toHaveCount(0);
});

for (const width of WIDTHS)
  test(`theme at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, THEME, width);
    await expect(page.frameLocator('[data-testid="theme-preview"]').getByRole('heading', { name: 'This week' })).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('the console page holds the shared tokens', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  expect(await page.locator('html').evaluate((h) => h.style.getPropertyValue('--color-text-default')), 'THE CONSOLE HAS THE SHARED TOKENS').not.toBe('');
});

test('for an agency with the Modern look its colours are shown, not offered', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await expect(page.locator('[data-state="look"]')).toHaveCount(0);
  await page.route('**/assets/config-theme-*.js', async (route) => {
    const r = await route.fetch();
    const body = (await r.text()).replace(/("?)overlay\1:\s*\{/, (at) => `${at}"look":"modern","brand":{"color":"#0f766e"},`);
    await route.fulfill({ response: r, body });
  });
  await page.reload();
  await expect(page.locator('[data-state="look"]'), 'THE PAGE SAYS WHERE THE COLOURS COME FROM').toBeVisible();
  await expect(page.locator('[data-token="color.brand.primary"]')).toContainText('#0f766e');
  await expect(page.getByLabel('Primary', { exact: true })).toBeDisabled();
});
