// G-PCM2-MENU: at the compact size the web header's own controls (light/dark, search) fold into one user menu button
// instead of a row of buttons under the page title; from medium up they stay in the bar. The menu is a menu button:
// arrow keys move, Escape closes and gives focus back, the scheme item is a checkbox, search opens the same dialog.
import { expect, test } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };

test('G-PCM2-MENU web compact: dark mode and search fold into the user menu', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const header = page.locator('header.top');
  await expect(header.getByRole('switch', { name: 'Dark mode' }), 'G-PCM2-MENU: NO SWITCH IN THE COMPACT BAR').toHaveCount(0);
  await expect(header.getByRole('button', { name: /^Search/ }), 'G-PCM2-MENU: NO SEARCH BUTTON IN THE COMPACT BAR').toHaveCount(0);
  const menuButton = header.getByRole('button', { name: 'Account' });
  await expect(menuButton, 'G-PCM2-MENU: ONE USER MENU BUTTON').toHaveAttribute('aria-haspopup', 'menu');
  // the title keeps one row with the bar's buttons beside it
  const title = (await header.getByRole('heading', { level: 1 }).boundingBox())!;
  const btn = (await menuButton.boundingBox())!;
  expect(Math.abs(title.y + title.height / 2 - (btn.y + btn.height / 2)), 'the menu button sits on the title row').toBeLessThan(24);

  await menuButton.click();
  await expect(menuButton).toHaveAttribute('aria-expanded', 'true');
  const menu = page.getByRole('menu', { name: 'Account' });
  const dark = menu.getByRole('menuitemcheckbox', { name: 'Dark mode' });
  await expect(menu.getByRole('menuitem', { name: 'Search' }), 'G-PCM2-MENU: THE MENU HOLDS SEARCH').toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(dark, 'G-PCM2-MENU: ARROWS MOVE IN THE MENU').toBeFocused();
  await expect(dark).toHaveAttribute('aria-checked', 'false');
  await page.keyboard.press('Enter');
  await expect(page.locator('.app'), 'G-PCM2-MENU: THE MENU TURNS DARK MODE ON').toHaveAttribute('data-scheme', 'dark');
  await expect(menu).toHaveCount(0);
  await expect(menuButton, 'focus goes back to the menu button').toBeFocused();
  await menuButton.click();
  await expect(menu.getByRole('menuitemcheckbox', { name: 'Dark mode' })).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('Escape');
  await expect(menu, 'G-PCM2-MENU: ESCAPE CLOSES').toHaveCount(0);
  await expect(menuButton).toBeFocused();

  // search from the menu, and Mod+K still opens it with the button folded
  await menuButton.click();
  await menu.getByRole('menuitem', { name: 'Search' }).click();
  await expect(page.getByRole('dialog'), 'G-PCM2-MENU: SEARCH OPENS FROM THE MENU').toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(menuButton, 'G-PCM2-MENU: CLOSING SEARCH GIVES FOCUS BACK TO THE MENU BUTTON').toBeFocused();
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog'), 'G-PCM2-MENU: CTRL K STILL OPENS SEARCH').toBeVisible();
});

test('G-PCM2-MENU web medium and up: the controls stay in the bar, no user menu', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const header = page.locator('header.top');
  await expect(header.getByRole('switch', { name: 'Dark mode' }), 'G-PCM2-MENU: THE WIDE BAR KEEPS ITS SWITCH').toBeVisible();
  await expect(header.getByRole('button', { name: /^Search/ })).toBeVisible();
  await expect(header.getByRole('button', { name: 'Account' })).toHaveCount(0);
});
