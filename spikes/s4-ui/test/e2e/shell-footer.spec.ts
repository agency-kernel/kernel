// Shell footer items and the light/dark switch (G29): the help link sits at the foot of the sidebar (web and native)
// and under "more" on a phone; the web header's switch turns dark mode on and off and the choice survives a reload.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };
const nav = (page: Page) => page.getByRole('navigation');
const lastNavLink = (page: Page) => nav(page).getByRole('link').last();

test('(footer) web: the help link is the last item of the sidebar, in its own list at the foot', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await expect(lastNavLink(page)).toHaveText(/Help/);
  const foot = await nav(page).locator('.nav-footer').boundingBox();
  const main = await nav(page).locator('ul').first().boundingBox();
  expect(foot!.y).toBeGreaterThan(main!.y + main!.height);
});

test('(footer) native: the help link is the last item of the sidebar; no switch is drawn', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(NATIVE, COORD, 'native-1.4'), true));
  await expect(lastNavLink(page)).toHaveText(/Help/);
  await expect(page.getByRole('switch')).toHaveCount(0);
});

test('(footer) web phone: the help link is not a tab; it is under "more"', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  await expect(nav(page).getByRole('link', { name: /Help/ })).toHaveCount(0);
  await nav(page).getByRole('button', { name: /More/ }).click();
  await expect(nav(page).getByRole('link', { name: /Help/ })).toBeVisible();
});

test('(scheme switch) web: the switch turns dark mode on and off; the choice survives a reload', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const sw = page.getByRole('switch', { name: 'Dark mode' });
  const app = page.locator('.app');
  await expect(sw).toHaveAttribute('aria-checked', 'false');
  await expect(app).toHaveAttribute('data-scheme', 'light');
  await sw.focus();
  await page.keyboard.press('Space');
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  await expect(app).toHaveAttribute('data-scheme', 'dark');
  await page.reload();
  await expect(page.getByRole('switch', { name: 'Dark mode' })).toHaveAttribute('aria-checked', 'true');
  await expect(app).toHaveAttribute('data-scheme', 'dark');
  await page.getByRole('switch', { name: 'Dark mode' }).click();
  await expect(app).toHaveAttribute('data-scheme', 'light');
});
