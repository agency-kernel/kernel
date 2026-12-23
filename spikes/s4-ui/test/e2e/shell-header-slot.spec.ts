// The shell header's mode switch (G29, walkthrough row 10) on web and native: `nav.mode_switch` is drawn in the
// header (banner), the open mode is current, a press opens the other mode and the switch stays in the header there.
// Pruning, the two-option floor and the client gate are in test/unit/shell-header-slot.test.ts.
import { test, expect, type Page } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const PLAN = { tenant: 'brightpath', roles: 'planner', route: 'page.planning' };
const SWITCH = { label: 'View', options: [{ label: 'Planning', route: 'page.planning', icon: 'calendar' }, { label: 'Learners', route: 'page.learners' }] };

// every screen document gets the switch, as a declared `mode_switch` would give it after the compiler's walk
function withHeaderSwitch(page: Page) {
  return page.route('**/docs/**', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen' && doc.nav) doc.nav.mode_switch = SWITCH;
    await route.fulfill({ response: res, json: doc });
  });
}

test('(header switch) web: in the header, the open mode current; a press opens the other mode, still in the header', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withHeaderSwitch(page);
  noErrors(await open(page, url(WEB, PLAN, 'web-1'), false));
  const sw = page.getByRole('banner').getByRole('navigation', { name: 'View' });
  await expect(sw.getByRole('link', { name: 'Planning' })).toHaveAttribute('aria-current', 'page');
  await expect(sw.locator('svg[data-icon="calendar"]')).toHaveCount(1);
  await sw.getByRole('link', { name: 'Learners' }).focus();
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/#\/page\.learners/);
  await expect(sw.getByRole('link', { name: 'Learners' })).toHaveAttribute('aria-current', 'page');
  await expect(sw.getByRole('link', { name: 'Planning' })).not.toHaveAttribute('aria-current', 'page');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('(header switch) native: in the banner, the open mode plain text; a press opens the other mode', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withHeaderSwitch(page);
  noErrors(await open(page, url(NATIVE, PLAN, 'native-1.4'), true));
  const sw = page.getByRole('banner').getByRole('navigation', { name: 'View' });
  await expect(sw.getByText('Planning')).toBeVisible();
  await expect(sw.getByRole('link', { name: 'Planning' })).toHaveCount(0);
  await sw.getByRole('link', { name: 'Learners' }).click();
  await expect(page).toHaveURL(/#\/page\.learners/);
  await expect(sw.getByRole('link', { name: 'Planning' })).toBeVisible();
  await expect(sw.getByRole('link', { name: 'Learners' })).toHaveCount(0);
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('(header switch) absent: no switch in the header, as before', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, PLAN, 'web-1'), false));
  await expect(page.getByRole('banner').getByRole('navigation')).toHaveCount(0);
});

// G-PCC-PW11: the switch marks the mode the open page belongs to. The modes' ids, and the navigation items' contexts,
// as the compiler sends them (test/unit/mode-switch-context.test.ts): the groups page is in person, the other pages
// name no mode and keep the one last chosen in the tab.
const MODES = { label: 'Mode', options: [{ id: 'on_site', label: 'On site', route: 'page.planning' }, { id: 'remote', label: 'Remote', route: 'page.learners' }] };
function withModes(page: Page) {
  return page.route('**/docs/**', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen' && doc.nav) {
      doc.nav.mode_switch = MODES;
      for (const it of [...doc.nav.items, ...doc.nav.more]) if (it.id === 'groups') it.contexts = ['on_site'];
    }
    await route.fulfill({ response: res, json: doc });
  });
}

test('(header switch) web: a page of one mode marks it; a page of no mode keeps the mode last chosen', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withModes(page);
  noErrors(await open(page, url(WEB, PLAN, 'web-1'), false));
  const sw = page.getByRole('banner').getByRole('navigation', { name: 'Mode' });
  // `page` on the mode's own route, `true` on another page of the mode (its link leads elsewhere)
  const current = (name: string, how = 'true') => expect(sw.getByRole('link', { name })).toHaveAttribute('aria-current', how);
  await sw.getByRole('link', { name: 'Remote' }).click();
  await expect(page).toHaveURL(/#\/page\.learners/);
  await current('Remote', 'page');
  // a page that names no mode: the one chosen stays marked
  await page.goto(url(WEB, { ...PLAN, route: 'page.my_week' }, 'web-1'));
  await expect(page).toHaveURL(/page\.my_week/);
  await current('Remote');
  await expect(sw.getByRole('link', { name: 'On site' })).not.toHaveAttribute('aria-current');
  // the groups page is in person: its mode is marked, and kept for the next page that names none
  await page.goto(url(WEB, { ...PLAN, route: 'page.cohorts' }, 'web-1'));
  await expect(page).toHaveURL(/page\.cohorts/);
  await current('On site');
  // and it looks marked, not only to a screen reader
  const bg = (name: string) => sw.getByRole('link', { name }).evaluate((e) => getComputedStyle(e).backgroundColor);
  expect(await bg('On site'), 'PW11 WEB: THE PAGE MODE LOOKS MARKED').not.toBe(await bg('Remote'));
  await page.goto(url(WEB, { ...PLAN, route: 'page.my_week' }, 'web-1'));
  await expect(page).toHaveURL(/page\.my_week/);
  await current('On site');
  // the marked mode still opens its own route
  await sw.getByRole('link', { name: 'On site' }).click();
  await expect(page).toHaveURL(/#\/page\.planning/);
  await current('On site', 'page');
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('(header switch) native: a page of one mode shows it bold, still a link to the mode', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withModes(page);
  noErrors(await open(page, url(NATIVE, { ...PLAN, route: 'page.cohorts' }, 'native-1.4'), true));
  const sw = page.getByRole('banner').getByRole('navigation', { name: 'Mode' });
  const weight = (name: string) => sw.getByRole('link', { name }).evaluate((e) => Number(getComputedStyle(e).fontWeight));
  expect(await weight('On site'), 'PW11 NATIVE: THE PAGE MODE IS MARKED').toBeGreaterThanOrEqual(700);
  expect(await weight('Remote')).toBeLessThan(700);
  await sw.getByRole('link', { name: 'On site' }).click();
  await expect(page, 'PW11 NATIVE: THE MARKED MODE OPENS ITS ROUTE').toHaveURL(/#\/page\.planning/);
  await expect(sw.getByRole('link', { name: 'On site' }), 'on its own route it is plain text').toHaveCount(0);
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
