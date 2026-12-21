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

// G-PCL-8 in the browser: the group label's case, its expanded look and its icon, read as computed styles (a CSS
// refactor that drops a token keeps no source-text check green).
test('(menu groups) web: G-PCL-8 nav.group.transform and nav.group.expanded.* reach the group button', async ({ page }) => {
  const { compileTheme, loadTenant } = await import('@s4/compiler');
  const { core } = await import('../unit/helpers');
  const files: any = loadTenant('brightpath');
  const theme = { ...files.theme, set: { ...(files.theme?.set ?? {}), 'nav.group.transform': 'none', 'nav.group.expanded.background': '#ee6600', 'nav.group.expanded.text': '#ffffff' } };
  await page.route('**/theme/brightpath/*.json', (route) => {
    const m = /^(light|dark|high-contrast)-(compact|comfortable|spacious)$/.exec(new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', ''));
    return m
      ? route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(compileTheme(core.tokens, core.resolver, theme, m[1], m[2], files.packTheme)) })
      : route.fallback();
  });
  await page.setViewportSize({ width: 1000, height: 900 });
  noErrors(await open(page, url(WEB, BOTH, 'web-1'), false));
  const look = (name: string) => group(page, name).evaluate((el) => { const s = getComputedStyle(el); return { tr: s.textTransform, bg: s.backgroundColor, fg: s.color }; });
  const open1 = await look('Setup');
  expect(open1).toEqual({ tr: 'none', bg: 'rgb(238, 102, 0)', fg: 'rgb(255, 255, 255)' });
  const closed = await look('Finance');
  expect(closed.tr).toBe('none');
  expect(closed.bg, 'a closed group keeps the resting fill').not.toBe('rgb(238, 102, 0)');
  await group(page, 'Finance').click();
  expect((await look('Finance')).bg, 'opened, it takes the expanded fill').toBe('rgb(238, 102, 0)');
});
