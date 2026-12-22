import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, PLATFORM_PAGES, TENANT_PAGES, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';

test('signed out: the sign-in card, no navigation and no data', async ({ page }) => {
  await page.goto(`${FIXTURES}#/platform/agencies`);
  await expect(page.getByRole('heading', { name: 'Signed out' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Sign in' })).toHaveAttribute('href', '/');
  await expect(page.getByRole('navigation')).toHaveCount(0);
  await expect(page.getByText('Example Tutoring North')).toHaveCount(0);
});

test('a token in the fragment signs in and leaves the address bar', async ({ page }) => {
  await page.goto(`${FIXTURES}#token=abc&to=/platform/agencies`);
  await expect(page.getByRole('heading', { name: 'Agencies', level: 1 })).toBeVisible();
  expect(page.url()).not.toContain('abc');
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token'))).toBe('abc');
});

test('fixtures build: the agency list from the fixture, under the fixture banner', async ({ page }) => {
  await open(page, FIXTURES, '#/platform/agencies', 1280);
  await expect(page.getByRole('note')).toContainText('Fixture data');
  const rows = page.getByRole('table').locator('tbody tr');
  await expect(rows).toHaveCount(3);
  await expect(rows.first()).toContainText('Example Tutoring North');
  await expect(rows.first()).toContainText('Live');
  await rows.first().getByRole('link').click();
  await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${T1}/home$`));
});

test('product build: no fixture, the agency list is not connected', async ({ page }) => {
  await open(page, LIVE, '#/platform/agencies', 1280);
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/platform/tenants');
  await expect(page.getByRole('note')).toHaveCount(0);
  await expect(page.getByRole('table')).toHaveCount(0);
  await expect(page.getByText('Example Tutoring')).toHaveCount(0);
});

test('French strings', async ({ page }) => {
  await open(page, LIVE, '#/platform/agencies', 1280, '?locale=fr');
  await expect(page.getByRole('heading', { name: 'Agences', level: 1 })).toBeVisible();
  await expect(page.locator('[data-state="not-connected"] h2')).toHaveText('Non connecté');
  expect(await page.evaluate(() => document.documentElement.lang)).toBe('fr');
});

test('phone width: the navigation opens from the menu button and closes on a page change', async ({ page }) => {
  await open(page, FIXTURES, '#/platform/home', 390);
  const nav = page.getByRole('navigation', { name: 'Console' });
  await expect(nav).toBeHidden();
  const menu = page.getByRole('button', { name: 'Console' });
  await menu.click();
  await expect(menu).toHaveAttribute('aria-expanded', 'true');
  await nav.getByRole('link', { name: 'Agencies' }).click();
  await expect(nav).toBeHidden();
  await expect(page.getByRole('heading', { name: 'Agencies', level: 1 })).toBeVisible();
});

for (const width of WIDTHS)
  for (const [base, label] of [[LIVE, 'product'], [FIXTURES, 'fixtures']] as const) {
    test(`every page at ${width} px (${label} build): its heading, a state or content, no sideways scroll`, async ({ page }) => {
      const hashes = [...PLATFORM_PAGES.map((p) => `#/platform/${p}`), ...TENANT_PAGES.map((p) => `#/agency/${T1}/${p}`)];
      await open(page, base, hashes[0], width);
      for (const h of hashes) {
        await page.evaluate((x) => (location.hash = x), h);
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
        // one page body, directly in the page (the overview's cards carry their own states inside it)
        await expect(page.locator('main.content').locator(':is([data-state="not-connected"], .card.error, table, .settings, .theme, .modules, .messages, .publish, .overview, .screens):not(:is(.overview, .screens) *)')).toHaveCount(1);
        expect(await noSidewaysScroll(page), h).toBe(true);
      }
    });
  }

test('strings: English and French have the same keys, in sorted order', async () => {
  const { readFileSync } = await import('node:fs');
  const read = (l: string) => Object.keys(JSON.parse(readFileSync(new URL(`../../console/src/i18n/${l}.json`, import.meta.url), 'utf8')));
  const en = read('en');
  expect(read('fr')).toEqual(en);
  expect(en).toEqual([...en].sort());
});
