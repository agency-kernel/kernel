import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Screens page (ADR 030, owner's design 21 Dec): the screen list with a changed mark, audience chips that pick
// the preview's role, a live preview per device and language, and the draft counter that leads to Changes & publish.
const T1 = '00000000-0000-4000-8000-00000000a001';
const SCREENS = `#/tenant/${T1}/screens`;
const columns = (page: Page) => page.getByTestId('preview').locator('[data-node="list"] th').allInnerTexts();

test('the product build shows the page as not connected until the endpoint lands', async ({ page }) => {
  await open(page, LIVE, SCREENS, 1280);
  await expect(page.getByRole('heading', { name: 'Screens', level: 1 })).toBeVisible();
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/screen-overlays');
});

test('screen list with a changed mark; the preview applies the draft', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const list = page.getByRole('navigation', { name: 'Screens', exact: true });
  await expect(list.locator('[data-route="route.learners"]')).toContainText('changed');
  await expect(list.locator('[data-route="route.reports"]')).not.toContainText('changed');
  // group_id is hidden in the fixture's draft
  expect(await columns(page)).toEqual(['Last name', 'First name', 'Level', 'Mode', 'Status']);
});

test('audience is a filter: a chip picks the role the preview is shown as', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const chips = page.getByRole('group', { name: 'Audience' });
  await expect(chips.getByRole('button', { name: 'All roles' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('Preview as All roles')).toBeVisible();
  await chips.getByRole('button', { name: 'tutor' }).click();
  await expect(chips.getByRole('button', { name: 'tutor' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('Preview as tutor')).toBeVisible();
});

test('the draft counter leads to Changes & publish', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const count = page.getByTestId('draft-count');
  await expect(count).toHaveText(/^\d+ changes? in draft · Review$/);
  await expect(count).toHaveAttribute('href', `#/tenant/${T1}/publish`);
});

for (const width of WIDTHS)
  test(`phone and desktop preview, no sideways scroll at ${width}`, async ({ page }) => {
    await open(page, FIXTURES, SCREENS, width);
    await page.getByRole('group', { name: 'Device' }).getByRole('button', { name: 'Phone' }).click();
    await expect(page.getByTestId('preview')).toHaveClass(/mobile/);
    expect(await noSidewaysScroll(page)).toBe(true);
  });
