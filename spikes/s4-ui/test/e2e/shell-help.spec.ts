// The shell's help panel (bo-help-content item 3): the footer help item opens it on the web; it shows the help text of
// the person's own role, the agency's phone and its help page, and closes with Escape or its close button. A client
// without the panel (native) keeps the item's link (tests/e2e/shell-footer.spec.ts).
import { expect, test, type Page } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };
const nav = (page: Page) => page.getByRole('navigation');
const panel = (page: Page) => page.getByRole('dialog', { name: 'Help' });

test('(help) web: the footer item opens the panel with my own text, the phone and the help page', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const item = nav(page).getByRole('link', { name: 'Help' });
  await expect(item).toHaveAttribute('aria-haspopup', 'dialog');
  await item.click();
  await expect(panel(page), 'web help: the footer help item opens the help panel').toBeVisible();
  await expect(panel(page)).toContainText('Questions about rounds and the team?');
  await expect(panel(page)).not.toContainText('A problem on a visit?');
  await expect(panel(page).getByRole('link', { name: '+44 20 7946 0000' })).toHaveAttribute('href', 'tel:+442079460000');
  await expect(panel(page).getByRole('link', { name: 'Open the help page' })).toHaveAttribute('href', 'https://help.northwind.example/carers');
  await page.keyboard.press('Escape');
  await expect(panel(page)).toHaveCount(0);
  // the address did not change: the panel is no page
  expect(page.url()).toContain('page.team');
});

test('(help) web phone: under "more", a carer reads the carer text only; the close button closes it', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  await nav(page).getByRole('button', { name: /More/ }).click();
  await nav(page).getByRole('link', { name: /Help/ }).click();
  await expect(panel(page)).toContainText('A problem on a visit? Call the office, day or night.');
  await expect(panel(page)).not.toContainText('Questions about rounds');
  const box = await panel(page).boundingBox();
  expect(box!.width).toBeLessThanOrEqual(360);
  await panel(page).getByRole('button', { name: 'Close' }).click();
  await expect(panel(page)).toHaveCount(0);
});

test('(help) web keyboard: Tab stays in the panel, Escape closes it from anywhere inside, focus goes back to the item', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const item = nav(page).getByRole('link', { name: 'Help' });
  await item.focus();
  await page.keyboard.press('Enter');
  await expect(panel(page)).toBeVisible();
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press('Tab');
    expect(await panel(page).evaluate((d) => d.contains(document.activeElement)), `web help keyboard: Tab ${i + 1} stays in the panel`).toBe(true);
  }
  await page.keyboard.press('Escape');
  await expect(panel(page)).toHaveCount(0);
  await expect(item, 'web help keyboard: focus is back on the help item').toBeFocused();
  // a click on the text, then Escape: still closes
  await item.click();
  await panel(page).getByText('Questions about rounds and the team?').click();
  await page.keyboard.press('Escape');
  await expect(panel(page), 'web help keyboard: Escape closes after a click inside').toHaveCount(0);
});

test('(help) web: a modified click is left to the browser (a new tab on the help page), no panel', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  // after the app's own handler: note whether it kept the link's default, then stop the tab (no outside host here)
  await page.evaluate(() =>
    document.addEventListener('click', (e) => {
      (window as unknown as { kept: boolean }).kept = !e.defaultPrevented;
      e.preventDefault();
    }),
  );
  await nav(page).getByRole('link', { name: 'Help' }).click({ modifiers: ['ControlOrMeta'] });
  expect(await page.evaluate(() => (window as unknown as { kept: boolean }).kept), 'web help: a modified click follows the link').toBe(true);
  await expect(panel(page)).toHaveCount(0);
  await nav(page).getByRole('link', { name: 'Help' }).click();
  expect(await page.evaluate(() => (window as unknown as { kept: boolean }).kept), 'a plain click opens the panel instead').toBe(false);
  await expect(panel(page)).toBeVisible();
});
