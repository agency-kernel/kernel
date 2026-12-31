import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, PLATFORM_PAGES, TENANT_PAGES, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';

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

const LIST = {
  items: [
    { id: T1, name: 'Served North', environment: 'production', placement: 'own_database', suspended: false, suspended_at: null },
    { id: T2, name: 'Served South', environment: 'sandbox', placement: 'elsewhere', suspended: true, suspended_at: '2026-12-22T08:00:00Z' },
  ],
};

test('product build: the agency list is the server\'s, asked with the token and for no agency', async ({ page }) => {
  const asked: { auth?: string; tenant?: string }[] = [];
  await page.route('**/v1/platform/tenants', (r) => {
    asked.push({ auth: r.request().headers().authorization, tenant: r.request().headers()['x-tenant'] });
    return r.fulfill({ json: LIST });
  });
  await open(page, LIVE, '#/platform/agencies', 1280);
  const rows = page.getByRole('table').locator('tbody tr');
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText('Served North');
  await expect(rows.nth(0)).toContainText('Live');
  await expect(rows.nth(0)).toContainText('Own database');
  await expect(rows.nth(1)).toContainText('Suspended since Dec 22, 2026');
  // a value the console has no words for shows as sent, never as another value
  await expect(rows.nth(1)).toContainText('sandbox');
  await expect(rows.nth(1)).toContainText('elsewhere');
  await expect(page.getByRole('note')).toHaveCount(0);
  await expect(page.getByText('Example Tutoring')).toHaveCount(0);
  expect(asked).toEqual([{ auth: 'Bearer test-token', tenant: undefined }]);
});

test("product build: a token that is no operator's is refused, and no agency is listed", async ({ page }) => {
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ status: 403, json: { code: 'platform.not_operator', params: {}, status: 403 } }));
  await open(page, LIVE, '#/platform/agencies', 1280);
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(page.getByRole('table')).toHaveCount(0);
});

test('French strings', async ({ page }) => {
  await open(page, LIVE, '#/agency/00000000-0000-4000-8000-00000000a001/theme', 1280, '?locale=fr');
  await expect(page.getByRole('heading', { name: 'Thème et marque', level: 1 })).toBeVisible();
  // the people of an agency still wait for their endpoint: that part shows the not connected state
  await page.evaluate(() => (location.hash = '#/agency/00000000-0000-4000-8000-00000000a001/access'));
  await page.getByRole('button', { name: 'Personnes' }).click();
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
        // one page body, directly in the page (the overview's cards and the publish page's tables, its diff and the
        // agency's activity, the Support page's team and its requests, and the platform home's numbers and log, the Versions page's packs and its try, the Popups page's list, editor and save, and the Messages page's texts and its automatic messages, carry their own states inside it)
        await expect(page.locator('main.content').locator(':is([data-state="not-connected"], .card.error, table, .settings, .theme, .modules, .messages-page, .publish, .overview, .screens, .support-page, .platform-home, .packs, .roles-page, .popups-page):not(:is(.messages-page, .overview, .screens, .publish, .support-page, .platform-home, .packs, .roles-page, .popups-page) *)')).toHaveCount(1);
        expect(await noSidewaysScroll(page), h).toBe(true);
      }
    });
  }

// The CI runner has none of this container's fonts: its fallback (DejaVu Sans) is wider. A field as wide as its longest
// option pushed a page past 390 px there only (settings, then access: ds-console-4 runs of 30 Dec), so every page is
// also drawn in that font here.
test('every page at 390 px in a wider font (fixtures build): no sideways scroll', async ({ page }) => {
  const hashes = [...PLATFORM_PAGES.map((p) => `#/platform/${p}`), ...TENANT_PAGES.map((p) => `#/agency/${T1}/${p}`)];
  await open(page, FIXTURES, hashes[0], 390);
  await page.addStyleTag({ content: '* { font-family: "DejaVu Sans", "Verdana", sans-serif !important; }' });
  for (const h of hashes) {
    await page.evaluate((x) => (location.hash = x), h);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(page.locator('main.content').locator(':is([data-state="not-connected"], .card.error, table, .settings, .theme, .modules, .messages-page, .publish, .overview, .screens, .support-page, .platform-home, .packs, .roles-page, .popups-page):not(:is(.messages-page, .overview, .screens, .publish, .support-page, .platform-home, .packs, .roles-page, .popups-page) *)')).toHaveCount(1);
    expect(await noSidewaysScroll(page), `EVERY PAGE STAYS INSIDE 390 PX IN A WIDER FONT: ${h}`).toBe(true);
  }
});

test('strings: English and French have the same keys, in sorted order', async () => {
  const { readFileSync } = await import('node:fs');
  const read = (l: string) => Object.keys(JSON.parse(readFileSync(new URL(`../../console/src/i18n/${l}.json`, import.meta.url), 'utf8')));
  const en = read('en');
  expect(read('fr')).toEqual(en);
  expect(en).toEqual([...en].sort());
});
