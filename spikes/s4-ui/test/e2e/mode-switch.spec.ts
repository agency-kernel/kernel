// mode-switch@1 (Phase 1) on web and native: one link per mode, the open one marked current, a click opens the
// other mode's route. Options the principal may not open never reach the document (test/unit/mode-switch.test.ts).
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const PLAN = { tenant: 'brightpath', roles: 'planner', route: 'page.planning' };
function withModes(page: any) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    // only the planning page gets the switch (the click opens the learners page through the same handler)
    if (doc.kind === 'screen' && doc.route === 'page.planning' && Array.isArray(doc.root?.children))
      doc.root.children.unshift({
        type: 'block',
        id: 'modes',
        block: 'mode-switch@1',
        props: { label: 'View', options: [{ label: 'Planning', route: 'page.planning', icon: 'calendar' }, { label: 'Learners', route: 'page.learners' }] },
        actions: [],
      });
    await route.fulfill({ response: res, json: doc });
  });
}

test('web: the open mode is current, the other a link to its route', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withModes(page);
  noErrors(await open(page, url(WEB, PLAN, 'web-1'), false));
  const nav = page.getByRole('navigation', { name: 'View' });
  await expect(nav.getByRole('link', { name: 'Planning' })).toHaveAttribute('aria-current', 'page');
  await expect(nav.getByRole('link', { name: 'Learners' })).not.toHaveAttribute('aria-current', 'page');
  await expect(nav.locator('svg[data-icon="calendar"]')).toHaveCount(1);
  await nav.getByRole('link', { name: 'Learners' }).click();
  await expect(page).toHaveURL(/#\/page\.learners/);
  // the next page's document is still in the route handler: let it settle, then stop intercepting
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('native: the open mode is plain text, the other a link to its route', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withModes(page);
  noErrors(await open(page, url(NATIVE, PLAN, 'native-1.4'), true));
  const nav = page.getByRole('navigation', { name: 'View' });
  await expect(nav.getByText('Planning')).toBeVisible();
  await expect(nav.getByRole('link', { name: 'Planning' })).toHaveCount(0);
  await nav.getByRole('link', { name: 'Learners' }).click();
  await expect(page).toHaveURL(/#\/page\.learners/);
  await page.waitForLoadState('networkidle');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
