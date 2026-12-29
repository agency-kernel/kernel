// f-app-language part 3, web: with two languages or more offered (`GET /v1/languages`), the user menu lists them
// by their own names, the shown one checked; a choice shows the app in it and is kept on the device. With none
// offered the menu has no language items. Opened with no language asked, the app takes the browser's if offered.
// The phone app (part 4): the same languages as a radio group in its header, a choice shown at once.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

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

// part 5: the page loads again in the new language, so over a form being filled the person is asked first; taken
// back, the page and its input stay as they were.
test('f-app-language web: a switch over a form being filled asks first', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withLanguages(page, ['en', 'fr']);
  const CARER = { tenant: COORD.tenant, roles: 'carer', route: 'page.visit', args: 'id=v2' };
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  const box = page.locator('main').getByRole('textbox').first();
  await box.fill('Ate well');
  const asked: string[] = [];
  page.once('dialog', (d) => (asked.push(d.message()), d.dismiss()));
  await page.locator('header.top').getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menu', { name: 'Account' }).getByRole('menuitemradio', { name: 'Français' }).click();
  await expect.poll(() => asked.length, 'f-app-language: A SWITCH OVER A FORM DID NOT ASK').toBe(1);
  expect(asked[0]).toBe('The form you are filling in will be lost. Change the language anyway?');
  await expect(page, 'f-app-language: A SWITCH TAKEN BACK WAS SHOWN').toHaveURL(/[?&]locale=en/);
  await expect(box, 'f-app-language: THE INPUT WAS LOST').toHaveValue('Ate well');
  expect(await page.evaluate(() => localStorage.getItem('s4.language')), 'f-app-language: A SWITCH TAKEN BACK WAS KEPT').toBeNull();
  page.once('dialog', (d) => d.accept());
  await page.locator('header.top').getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menu', { name: 'Account' }).getByRole('menuitemradio', { name: 'Français' }).click();
  await expect(page, 'f-app-language: A SWITCH AGREED TO WAS NOT SHOWN').toHaveURL(/[?&]locale=fr/);
  await page.locator('.app[data-state="ready"]').waitFor();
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
test('f-app-language native: the header offers the languages, a choice shows the app in it', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await withLanguages(page, ['en', 'fr']);
  noErrors(await open(page, url(NATIVE, COORD, 'native-1.4'), true));
  const group = page.getByRole('radiogroup', { name: 'Language' });
  await expect(group.getByRole('radio', { name: 'English' }), 'f-app-language: THE SHOWN LANGUAGE IS CHECKED').toHaveAttribute('aria-checked', 'true');
  await group.getByRole('radio', { name: 'Français' }).click();
  await expect(page.getByRole('radiogroup', { name: 'Langue' }), 'f-app-language: THE PHONE APP SHOWS THE CHOICE').toBeVisible();
  await expect(page.getByRole('radio', { name: 'Français' })).toHaveAttribute('aria-checked', 'true');
  expect(await page.evaluate(() => localStorage.getItem('s4.language')), 'f-app-language: THE CHOICE IS KEPT').toBe('fr');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('f-app-language native: no languages offered, no choice in the header', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await withLanguages(page, []);
  noErrors(await open(page, url(NATIVE, COORD, 'native-1.4'), true));
  await expect(page.getByRole('radiogroup'), 'f-app-language: NO CHOICE WITHOUT A LIST').toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

// rev8 #348: on the records API the API is rebuilt for the new language, so the languages are read again; the
// choice must not spring back to the address's language then.
test('f-app-language native, records API: a choice holds when the languages are read again', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  let reads = 0;
  await page.route('**/v1/**', (route) => {
    if (new URL(route.request().url()).pathname.endsWith('/v1/languages')) {
      reads++;
      return route.fulfill({ json: { offered: ['en', 'fr'], default: 'en' } });
    }
    return route.fulfill({ json: { items: [], rows: [], more: false } });
  });
  noErrors(await open(page, url(NATIVE, { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.sessions' }, 'native-1.4'), true));
  await expect.poll(() => reads).toBeGreaterThan(0);
  const before = reads;
  await page.getByRole('radiogroup', { name: 'Language' }).getByRole('radio', { name: 'Français' }).click();
  await expect.poll(() => reads, 'the languages are read again for the new API').toBeGreaterThan(before);
  await page.waitForLoadState('networkidle');
  await expect(page.getByRole('radio', { name: 'Français' }), 'f-app-language: THE CHOICE DOES NOT SPRING BACK').toHaveAttribute('aria-checked', 'true');
  await expect(page.getByRole('radiogroup', { name: 'Langue' })).toBeVisible();
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

// rev8 #348: the phone app takes the device's language and the kept choice when the address names none.
test.describe('a French browser, phone app', () => {
  test.use({ locale: 'fr-FR' });
  test('f-app-language native: with no language asked, the device language offered is taken, then the kept one', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await withLanguages(page, ['en', 'fr']);
    const bare = `${NATIVE}/?tenant=${COORD.tenant}&roles=${COORD.roles}&client=native-1.4#/${COORD.route}`;
    noErrors(await open(page, bare, true));
    await expect(page.getByRole('radio', { name: 'Français' }), 'f-app-language: THE PHONE APP TAKES THE DEVICE LANGUAGE').toHaveAttribute('aria-checked', 'true');
    await page.evaluate(() => localStorage.setItem('s4.language', 'en'));
    await page.reload();
    await expect(page.getByRole('radio', { name: 'English' }), 'f-app-language: THE PHONE APP TAKES THE KEPT CHOICE').toHaveAttribute('aria-checked', 'true');
    await page.waitForLoadState('networkidle');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
});
