// The shell's inbox bell (k-kb-inbox-bell): the web header shows the signed-in person's unread count and opens the page
// that lists their messages; native clients keep their plain shell (no inbox@1), like the search.
import { expect, test } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };

test('(bell) web: the header bell names the unread count and opens the inbox page', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  const bell = page.getByRole('banner').getByRole('link', { name: 'Inbox, 2 unread' });
  await expect(bell).toBeVisible();
  await expect(bell).toHaveAttribute('data-unread', '2');
  await bell.click();
  await expect(page.locator('.app')).toHaveAttribute('data-page', 'page.me');
  await expect(page.getByRole('heading', { level: 2, name: /Messages|Inbox/ })).toBeVisible();
});

test('(bell) web phone, French: the bell sits in the header, named in the reader\'s language', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  noErrors(await open(page, url(WEB, CARER, 'web-1', 'fr'), false));
  await expect(page.getByRole('banner').getByRole('link', { name: 'Messages, 2 non lus' })).toBeVisible();
});

test('(bell) native: no bell is drawn', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(NATIVE, CARER, 'native-1.4'), true));
  await expect(page.getByRole('link', { name: /Inbox/ })).toHaveCount(0);
});
