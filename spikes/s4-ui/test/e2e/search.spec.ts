// The shell's search (KB item 2): Mod+K (Ctrl+K here, Cmd+K on Apple platforms) or the header's Search button opens a
// modal dialog over the pruned navigation items and the record sources this role set may read and open. Keyboard only
// usable: arrows, Enter, Esc, Tab kept in the dialog, focus back to the opener.
import { expect, test, type Page } from '@playwright/test';
import { DEV, NATIVE, noErrors, open, url, WEB } from './util.ts';

const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.me' };
const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.me' };
const dialog = (page: Page) => page.getByRole('dialog');
const input = (page: Page) => dialog(page).getByRole('combobox');
const options = (page: Page) => dialog(page).getByRole('option');
const focusedLabel = (page: Page) => page.evaluate(() => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim() ?? '');

async function start(page: Page, base: string, who = CARER, locale = 'en') {
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(base, who, 'web-1', locale), false));
}

for (const [kind, base] of [['preview', WEB], ['dev (StrictMode)', DEV]] as const) {
  test(`(search) ${kind}: Ctrl+K opens it on the input; typing finds a record; Enter opens it`, async ({ page }) => {
    await start(page, base);
    await expect(dialog(page)).toHaveCount(0);
    await page.keyboard.press('Control+k');
    await expect(dialog(page)).toBeVisible();
    await expect(dialog(page)).toHaveAttribute('aria-modal', 'true');
    await expect(input(page)).toBeFocused();
    await input(page).fill('lunch');
    await expect(dialog(page).getByRole('group', { name: 'My visits today' }).getByRole('option')).toHaveText(['Lunch visit']);
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toHaveCount(0);
    await expect(page).toHaveURL(/#\/page\.visit\?id=v4$/);
  });
}

test('(search) keyboard: arrows move the active hit and wrap; Enter opens the active one', async ({ page }) => {
  await start(page, WEB);
  await page.keyboard.press('Control+k');
  await input(page).fill('care');
  // pages have no "care"; the carer's visits that do
  await expect(options(page)).toHaveText(['Morning care', 'Personal care', 'Evening care']);
  await expect(options(page).first()).toHaveAttribute('aria-selected', 'false');
  await page.keyboard.press('ArrowDown');
  await expect(options(page).nth(0)).toHaveAttribute('aria-selected', 'true');
  await expect(input(page)).toHaveAttribute('aria-activedescendant', (await options(page).nth(0).getAttribute('id'))!);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(options(page).nth(2)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowDown'); // wraps round to the first
  await expect(options(page).nth(0)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowUp'); // and back to the last
  await expect(options(page).nth(2)).toHaveAttribute('aria-selected', 'true');
  await page.keyboard.press('ArrowUp');
  await expect(options(page).nth(1)).toHaveAttribute('aria-selected', 'true');
  await expect(dialog(page).locator('[aria-selected="true"]')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(page).toHaveURL(/#\/page\.visit\?id=v3$/);
});

test('(search) Esc closes and focus goes back to the opener; Tab stays in the dialog', async ({ page }) => {
  await start(page, WEB);
  const link = page.getByRole('navigation').getByRole('link', { name: 'Planning' }).or(page.getByRole('navigation').getByRole('link').first()).first();
  await link.focus();
  const opener = await focusedLabel(page);
  await page.keyboard.press('Control+k');
  await expect(input(page)).toBeFocused();
  // the trap: input -> close button -> input, and Shift+Tab the other way round
  await page.keyboard.press('Tab');
  await expect(dialog(page).getByRole('button', { name: 'Close' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(input(page)).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(dialog(page).getByRole('button', { name: 'Close' })).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(input(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog(page)).toHaveCount(0);
  expect(await focusedLabel(page)).toBe(opener);
  // the header button opens it too, and Ctrl+K again closes it, back on that button
  const button = page.getByRole('button', { name: /^Search/ });
  await expect(button).toHaveAttribute('aria-keyshortcuts', 'Control+K');
  await button.click();
  await expect(input(page)).toBeFocused();
  await page.keyboard.press('Control+k');
  await expect(dialog(page)).toHaveCount(0);
  await expect(button).toBeFocused();
});

test('(search) pages and sources follow the role set: the coordinator searches all visits, the carer only their own', async ({ page }) => {
  await start(page, WEB, COORD);
  await page.keyboard.press('Control+k');
  await input(page).fill('');
  await expect(dialog(page).getByRole('group', { name: 'All visits' })).toBeVisible();
  await expect(dialog(page).getByRole('group', { name: 'My visits today' })).toHaveCount(0);
  await input(page).fill('planning');
  await expect(dialog(page).getByRole('group', { name: 'Pages' }).getByRole('option')).toHaveText(['Planning']);
  await page.keyboard.press('Escape');

  await start(page, WEB, CARER);
  await page.keyboard.press('Control+k');
  await expect(dialog(page).getByRole('group', { name: 'My visits today' })).toBeVisible();
  await expect(dialog(page).getByRole('group', { name: 'All visits' })).toHaveCount(0);
  await input(page).fill('planning');
  await expect(options(page)).toHaveCount(0);
  await expect(dialog(page).getByRole('status')).toHaveText('No match.');
});

test('(search) French: the dialog\'s texts and the sources\' names in the reader\'s language', async ({ page }) => {
  await start(page, WEB, COORD, 'fr');
  await page.getByRole('button', { name: /^Rechercher/ }).click();
  await expect(dialog(page).getByRole('heading')).toHaveText('Rechercher des pages et des fiches');
  await expect(dialog(page).getByRole('group', { name: 'Toutes les visites' })).toBeVisible();
  await input(page).fill('zzz');
  await expect(dialog(page).getByRole('status')).toHaveText('Aucun résultat.');
  await expect(dialog(page).getByRole('button', { name: 'Fermer' })).toBeVisible();
});

test('(search) native: no search (plain fallback), the page still renders', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(NATIVE, CARER, 'native-1.4'), true));
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
