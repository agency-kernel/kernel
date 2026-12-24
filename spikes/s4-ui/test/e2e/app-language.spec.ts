// f-app-language part 3, web: with two languages or more offered (`GET /v1/languages`), the user menu lists them
// by their own names, the shown one checked; a choice shows the app in it and is kept on the device. With none
// offered the menu has no language items. Opened with no language asked, the app takes the browser's if offered.
import { expect, test, type Page } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const USER_MENU = { items: [{ label: 'My profile', route: 'page.me', icon: 'user' }] };

function withLanguages(page: Page, offered: string[]) {
  return Promise.all([
    page.route('**/docs/**', async (route) => {
      const res = await route.fetch();
      const doc = await res.json();
      if (doc.kind === 'screen' && doc.nav) doc.nav.user_menu = USER_MENU;
      await route.fulfill({ response: res, json: doc });
    }),
    page.route(`**/data/${COORD.tenant}.json`, async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, json: { ...(await res.json()), languages: { offered, default: 'en' } } });
    }),
  ]);
}

test('f-app-language web: the user menu offers the languages and a choice is kept', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withLanguages(page, ['en', 'fr']);
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await page.locator('header.top').getByRole('button', { name: 'Account' }).click();
  const menu = page.getByRole('menu', { name: 'Account' });
  const english = menu.getByRole('menuitemradio', { name: 'English' });
  const french = menu.getByRole('menuitemradio', { name: 'Français' });
  await expect(english, 'f-app-language: THE SHOWN LANGUAGE IS CHECKED').toHaveAttribute('aria-checked', 'true');
  await expect(french, 'f-app-language: EACH LANGUAGE BY ITS OWN NAME').toHaveAttribute('aria-checked', 'false');
  await expect(french).toHaveAttribute('lang', 'fr');
  await french.click();
  await expect(page, 'f-app-language: A CHOICE SHOWS THE APP IN IT').toHaveURL(/[?&]locale=fr/);
  await page.locator('.app[data-state="ready"]').waitFor();
  await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
  await expect(page.locator('header.top').getByRole('button', { name: 'Compte' })).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem('s4.language')), 'f-app-language: THE CHOICE IS KEPT').toBe('fr');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('f-app-language web: no languages offered, no language items', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withLanguages(page, []);
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await page.locator('header.top').getByRole('button', { name: 'Account' }).click();
  await expect(page.getByRole('menu', { name: 'Account' }).getByRole('menuitemradio'), 'f-app-language: NO CHOICE WITHOUT A LIST').toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test.describe('a French browser', () => {
  test.use({ locale: 'fr-FR' });
  test('f-app-language web: opened with no language asked, the browser language offered is taken', async ({ page }) => {
    await withLanguages(page, ['en', 'fr']);
    await page.goto(`${WEB}/?tenant=${COORD.tenant}&roles=${COORD.roles}&client=web-1#/${COORD.route}`);
    await expect(page, 'f-app-language: THE BROWSER LANGUAGE IS TAKEN').toHaveURL(/[?&]locale=fr/);
    await page.locator('.app[data-state="ready"]').waitFor();
    await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
    await page.waitForLoadState('networkidle');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
});

for (const offered of [[], ['en', 'fr']]) {
  test(`f-app-language web: with the browser's storage blocked the app opens, no choice (${offered.length} offered)`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.addInitScript(() => {
      for (const name of ['localStorage', 'sessionStorage'])
        Object.defineProperty(window, name, { configurable: true, get: () => { throw new DOMException('blocked', 'SecurityError'); } });
    });
    await withLanguages(page, offered);
    noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
    await page.locator('header.top').getByRole('button', { name: 'Account' }).click();
    await expect(page.getByRole('menu', { name: 'Account' }).getByRole('menuitemradio'), 'f-app-language: NO RELOAD THAT WOULD SIGN OUT').toHaveCount(0);
    await expect(page, 'f-app-language: THE ADDRESS LANGUAGE STANDS').toHaveURL(/[?&]locale=en/);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
