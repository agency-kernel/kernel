// G-PCM2-MENU: at the compact size the web header's own controls (light/dark, search) fold into one user menu button
// instead of a row of buttons under the page title; from medium up they stay in the bar. The menu is a menu button:
// arrow keys move, Escape closes and gives focus back, the scheme item is a checkbox, search opens the same dialog.
import { expect, test } from '@playwright/test';
import { horizontalOverflow, noErrors, open, url, WEB } from './util.ts';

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

// G-PCC-PW10: a declared `user_menu` holds the header's controls at every size, after its own pages; its button
// shows the person's initials and name (from the profile query); search is an icon button with the shortcut in its
// tooltip. The document as the compiler sends it (test/unit/user-menu-every-size.test.ts).
const USER_MENU = { name_from: { query: 'q.me.profile', field: 'display_name' }, items: [{ label: 'My profile', route: 'page.me', icon: 'user' }] };
function withUserMenu(page: any) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen' && doc.nav) {
      doc.nav.user_menu = USER_MENU;
      doc.nav.sign_out = {};
    }
    await route.fulfill({ response: res, json: doc });
  });
}

test('G-PCC-PW10 web large: one named user menu holds the profile, dark mode and sign out; search is an icon', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withUserMenu(page);
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const header = page.locator('header.top');
  await expect(header.getByRole('switch', { name: 'Dark mode' }), 'G-PCC-PW10: NO TEXT SWITCH IN THE BAR').toHaveCount(0);
  await expect(header.getByRole('button', { name: 'Sign out', exact: true }), 'G-PCC-PW10: NO SIGN-OUT BUTTON IN THE BAR').toHaveCount(0);
  const search = header.getByRole('button', { name: 'Search', exact: true });
  await expect(search, 'G-PCC-PW10: SEARCH AS AN ICON').toHaveAttribute('title', /^Search \((Ctrl K|⌘K)\)$/);
  await expect(search.locator('svg[data-icon="search"]')).toHaveCount(1);
  const menuButton = header.getByRole('button', { name: 'Sam Rivera, Account' });
  await expect(menuButton, 'G-PCC-PW10: THE BUTTON NAMES THE PERSON').toBeVisible();
  await expect(menuButton.locator('.user-menu-initials')).toHaveText('SR');
  await expect(menuButton.locator('.user-menu-name')).toBeVisible();
  await menuButton.click();
  const menu = page.getByRole('menu', { name: 'Account' });
  const names = await menu.locator('[role^="menuitem"]').allInnerTexts();
  expect(names.map((n) => n.trim()), 'G-PCC-PW10: PAGES FIRST, THEN THE CONTROLS').toEqual(['My profile', 'Dark mode', 'Sign out']);
  await menu.getByRole('menuitem', { name: 'My profile' }).click();
  await expect(page).toHaveURL(/#\/page\.me/);
  await search.click();
  await expect(page.getByRole('dialog'), 'the icon opens the search').toBeVisible();
  await page.keyboard.press('Escape');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('G-PCC-PW10 web compact: the same menu, the initials alone, search in the menu', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await withUserMenu(page);
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  const menuButton = page.locator('header.top').getByRole('button', { name: 'Sam Rivera, Account' });
  await expect(menuButton.locator('.user-menu-initials')).toBeVisible();
  await expect(menuButton.locator('.user-menu-name')).toBeHidden();
  await menuButton.click();
  const names = await page.getByRole('menu', { name: 'Account' }).locator('[role^="menuitem"]').allInnerTexts();
  expect(names.map((n) => n.trim())).toEqual(['My profile', 'Search', 'Dark mode', 'Sign out']);
  await page.keyboard.press('Escape');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

const LONG = 'Maximiliana-Alexandrina Featherstonehaugh, Safeguarding manager, Regional coordinator, Quality reviewer';
for (const width of [375, 600, 768, 1440])
  test(`web ${width}: a long name in the user menu stays on one line, inside the window`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await withUserMenu(page);
    await page.route('**/data/**', async (route) => {
      const res = await route.fetch();
      await route.fulfill({ response: res, body: (await res.text()).replaceAll('Sam Rivera', LONG) });
    });
    noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
    const button = page.locator('header.top').getByRole('button', { name: `${LONG}, Account` });
    await expect(button, 'THE BUTTON SAYS THE WHOLE NAME').toBeVisible();
    const { scroll, client } = await horizontalOverflow(page);
    expect(scroll, 'A LONG NAME STAYS INSIDE THE WINDOW').toBeLessThanOrEqual(client);
    if (width === 375) return expect(button.locator('.user-menu-name')).toBeHidden();
    const text = await button.locator('.user-menu-name').evaluate((e) => ({ lines: e.getBoundingClientRect().height / parseFloat(getComputedStyle(e).lineHeight), cut: e.scrollWidth > e.clientWidth && getComputedStyle(e).textOverflow === 'ellipsis' && (e as HTMLElement).title === e.textContent, w: e.clientWidth }));
    expect(text.lines, 'ONE LINE').toBeLessThan(1.5);
    expect(text.w, 'some of the name is still read').toBeGreaterThan(80);
    if (width < 1000) expect(text.cut, 'IT ENDS IN AN ELLIPSIS, AND A POINTER SHOWS IT WHOLE').toBe(true);
  });
