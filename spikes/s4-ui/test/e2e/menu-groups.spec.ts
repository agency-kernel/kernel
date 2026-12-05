// Menu groups that open and close (KB item 4): each sidebar group's label is a disclosure button; a group marked
// collapsed starts closed, the group of the current page opens, the reader's choice wins until a page of that group
// is opened. Web and native draw the same thing.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const BOTH = { tenant: 'brightpath', roles: 'finance+planner', route: 'page.planning' };
const nav = (page: Page) => page.getByRole('navigation');
const group = (page: Page, name: string) => nav(page).getByRole('button', { name });
const link = (page: Page, name: string) => nav(page).getByRole('link', { name });

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`(menu groups) ${kind}: a collapsed group starts closed; its button opens and closes it`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    noErrors(await open(page, url(base, BOTH, client), kind === 'native'));
    await expect(group(page, 'Setup')).toHaveAttribute('aria-expanded', 'true');
    await expect(link(page, 'Groups')).toBeVisible();
    await expect(group(page, 'Finance')).toHaveAttribute('aria-expanded', 'false');
    await expect(link(page, 'Invoices')).toHaveCount(0);
    await group(page, 'Finance').click();
    await expect(group(page, 'Finance')).toHaveAttribute('aria-expanded', 'true');
    await expect(link(page, 'Invoices')).toBeVisible();
    await group(page, 'Setup').click();
    await expect(group(page, 'Setup')).toHaveAttribute('aria-expanded', 'false');
    await expect(link(page, 'Groups')).toHaveCount(0);
  });
}

test('(menu groups) web: the current page opens its group; closing it holds until another page of the group opens', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(WEB, { ...BOTH, route: 'page.invoices' }, 'web-1'), false));
  await expect(group(page, 'Finance')).toHaveAttribute('aria-expanded', 'true');
  await expect(link(page, 'Invoices')).toHaveAttribute('aria-current', 'page');
  await group(page, 'Finance').click();
  await expect(link(page, 'Invoices')).toHaveCount(0);
  // the keyboard reaches and works the button
  await group(page, 'Finance').focus();
  await page.keyboard.press('Enter');
  await expect(link(page, 'Analytics')).toBeVisible();
  await page.keyboard.press('Space');
  await expect(link(page, 'Analytics')).toHaveCount(0);
  // another page of the group (from the address) opens it again
  await page.evaluate(() => (location.hash = '#/page.analytics'));
  await expect(group(page, 'Finance')).toHaveAttribute('aria-expanded', 'true');
  await expect(link(page, 'Analytics')).toHaveAttribute('aria-current', 'page');
});
