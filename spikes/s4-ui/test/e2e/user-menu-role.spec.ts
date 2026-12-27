// G-PCC #380 (k-user-menu-role): the user menu's button names the reader's role in plain words after their name, as
// the compiler sends it (`nav.user_menu.role`, test/unit/user-menu-role.test.ts). A screen reader hears name, role,
// then the menu. At the compact size the bar keeps the initials, and the open menu starts with name and role (an item
// the arrows pass over). No sideways scroll at any width, even with two roles of the longest label the compiler takes.
import { expect, test } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const ROLE = 'Coordinator, Carer';
const MENU = { name_from: { query: 'q.me.profile', field: 'display_name' }, role: ROLE, items: [{ label: 'My profile', route: 'page.me', icon: 'user' }] };
function withRole(page: any, menu: object = MENU) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen' && doc.nav) doc.nav.user_menu = menu;
    await route.fulfill({ response: res, json: doc });
  });
}

// two roles of the longest label the compiler takes (USER_MENU_ROLE_MAX, 20 characters)
const LONG = `${'Coordinatrice régionale adjointe'.slice(0, 20)}, ${'Aidante de nuit et de week-end'.slice(0, 20)}`;

for (const width of [375, 768, 1440]) {
  test(`web ${width}: the user menu names the reader's role after their name`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await withRole(page);
    noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
    const button = page.locator('header.top').getByRole('button', { name: `Sam Rivera, ${ROLE}, Account` });
    await expect(button, 'USER MENU ROLE: THE BUTTON NAMES THE ROLE').toBeVisible();
    await expect(button, 'no tooltip: the role is not read twice').not.toHaveAttribute('title', /./);
    const shown = button.locator('.user-menu-name');
    if (width === 375) {
      await expect(shown, 'compact: the initials alone').toBeHidden();
      await expect(button.locator('.user-menu-initials')).toHaveText('SR');
    } else await expect(shown, 'USER MENU ROLE: THE ROLE FOLLOWS THE NAME').toHaveText(`Sam Rivera, ${ROLE}`);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, `no sideways scroll at ${width}px`).toBeLessThanOrEqual(0);
    // keyboard: the button opens the menu as before
    await button.focus();
    await page.keyboard.press('Enter');
    const menu = page.getByRole('menu', { name: 'Account' });
    await expect(menu).toBeVisible();
    const who = menu.getByRole('menuitem', { name: `Sam Rivera, ${ROLE}` });
    if (width === 375) {
      await expect(who, 'USER MENU ROLE: COMPACT MENU NAMES THE ROLE').toBeVisible();
      await expect(who).toHaveAttribute('aria-disabled', 'true');
      await expect(menu.getByRole('menuitem', { name: 'My profile' }), 'the arrows start on the first page, past the role').toBeFocused();
    } else await expect(who, 'wider: the button names the role, the menu does not repeat it').toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(button).toBeFocused();
    await page.waitForLoadState('networkidle');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

for (const width of [600, 768]) {
  test(`web ${width}: two roles of the longest label fit, with no sideways scroll`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await withRole(page, { ...MENU, role: LONG });
    noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
    await expect(page.locator('header.top').getByRole('button', { name: `Sam Rivera, ${LONG}, Account` })).toBeVisible();
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow, `USER MENU ROLE: NO SIDEWAYS SCROLL WITH LONG ROLES AT ${width}PX`).toBeLessThanOrEqual(0);
    await page.waitForLoadState('networkidle');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}

test('web 1440: with no name, the role names the button', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await withRole(page, { role: 'Coordinator', items: [] });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await expect(page.locator('header.top').getByRole('button', { name: 'Coordinator, Account' }), 'USER MENU ROLE: NO NAME, THE ROLE').toBeVisible();
  // the button is an icon: the role is drawn in the open menu too, for a sighted reader (rev8 NIT)
  await page.locator('header.top').getByRole('button', { name: 'Coordinator, Account' }).click();
  await expect(page.getByRole('menu').locator('.user-menu-role'), 'USER MENU ROLE: NO NAME, THE ROLE IN THE MENU').toHaveText('Coordinator');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
