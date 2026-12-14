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
