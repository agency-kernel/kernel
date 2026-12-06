// The inbox block (G34) on the northwind carer's own page: newest first, unread ones marked and counted; opening one
// (pointer or keyboard) shows it whole and marks it read; it can be marked unread again; texts in the reader's language.
import { expect, test, type Page } from '@playwright/test';
import { DEV, noErrors, open, url, WEB } from './util.ts';

const ME = { tenant: 'northwind-care', roles: 'carer', route: 'page.me' };
const block = (page: Page) => page.locator('[data-node="inbox"]');
const items = (page: Page) => block(page).locator('.inbox-item');

for (const [kind, base] of [['preview', WEB], ['dev (StrictMode)', DEV]] as const) {
  test(`(inbox) ${kind}: newest first, unread marked; opening one marks it read; mark unread again`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 900 });
    noErrors(await open(page, url(base, ME, 'web-1'), false));
    await expect(block(page).getByRole('heading', { name: 'Messages' })).toBeVisible();
    await expect(items(page)).toHaveCount(3);
    await expect(items(page).nth(0)).toContainText('Personal care has moved: it now starts at 10:30');
    await expect(items(page).nth(2)).toContainText('Reminder: Morning care starts at 07:30');
    await expect(items(page).nth(0)).toHaveAttribute('data-read', 'false');
    await expect(items(page).nth(2)).toHaveAttribute('data-read', 'true');
    await expect(block(page).locator('.inbox-count')).toHaveText('2 unread');
    // an unread message says so to a screen reader too
    await expect(items(page).nth(0).locator('.inbox-open')).toHaveAccessibleName(/^Unread: Personal care has moved/);

    const first = items(page).nth(0).locator('.inbox-open');
    await expect(first).toHaveAttribute('aria-expanded', 'false');
    await first.click();
    await expect(first).toHaveAttribute('aria-expanded', 'true');
    await expect(items(page).nth(0)).toHaveAttribute('data-read', 'true');
    await expect(block(page).locator('.inbox-count')).toHaveText('1 unread');

    await items(page).nth(0).getByRole('button', { name: 'Mark as unread' }).click();
    await expect(items(page).nth(0)).toHaveAttribute('data-read', 'false');
    await expect(block(page).locator('.inbox-count')).toHaveText('2 unread');
  });
}

test('(inbox) keyboard: Enter opens a message and marks it read; Enter again closes it', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(WEB, ME, 'web-1'), false));
  const second = items(page).nth(1).locator('.inbox-open');
  await second.focus();
  await page.keyboard.press('Enter');
  await expect(second).toHaveAttribute('aria-expanded', 'true');
  await expect(items(page).nth(1)).toHaveAttribute('data-read', 'true');
  await page.keyboard.press('Enter');
  await expect(second).toHaveAttribute('aria-expanded', 'false');
  await expect(items(page).nth(1)).toHaveAttribute('data-read', 'true');
});

test('(inbox) French: texts and templates in the reader\'s language', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(WEB, ME, 'web-1', 'fr'), false));
  await expect(items(page).nth(1)).toContainText('Shopping and walk à 14:00 est annulée');
  await expect(block(page).locator('.inbox-count')).toHaveText('2 non lus');
});

test('(inbox) a role the mock answers deny the inbox query to sees an error, never another person\'s messages', async ({ page }) => {
  await page.route(`${WEB}/data/northwind-care.json`, async (route) => {
    const data = await (await route.fetch()).json();
    data.cedar.roles.carer.queries = data.cedar.roles.carer.queries.filter((q: string) => q !== 'q.inbox');
    await route.fulfill({ json: data });
  });
  await page.setViewportSize({ width: 1000, height: 900 });
  await open(page, url(WEB, ME, 'web-1'), false);
  await expect(block(page).getByRole('alert')).toBeVisible();
  await expect(items(page)).toHaveCount(0);
});
