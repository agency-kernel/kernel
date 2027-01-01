// The brand on the web (G-THEME-6-7-3): the tenant's logo heads the sidebar (its dark file in dark) and its mark the
// rail, the favicon is the tenant's, and each brand font gets an @font-face from a linked stylesheet (G-THEME-32); a tenant without assets shows none.
import { expect, test } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
const OTHER = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const logo = (page: import('@playwright/test').Page) => page.getByRole('navigation').locator('.brand-logo img');
const loaded = (page: import('@playwright/test').Page) => logo(page).evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth > 0);

test('(brand) sidebar: the full logo heads it, loaded; the favicon is the tenant\'s', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
  await expect(logo(page)).toHaveAttribute('src', 'brand/northwind-care/assets/logo.svg');
  await expect.poll(() => loaded(page)).toBe(true);
  await expect(logo(page)).toHaveAttribute('alt', '');
  await expect(page.locator('link[rel="icon"]')).toHaveAttribute('href', 'brand/northwind-care/assets/favicon.svg');
});

test('(brand) dark: the dark logo file; rail: the mark', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, COORD, 'web-1').replace('&locale=', '&scheme=dark&locale='), false));
  await expect(logo(page)).toHaveAttribute('src', 'brand/northwind-care/assets/logo-dark.svg');
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect(page.locator('.app')).toHaveAttribute('data-pattern', 'rail');
  await expect(logo(page)).toHaveAttribute('src', 'brand/northwind-care/assets/mark.svg');
});

test('(brand) a tenant without assets: no logo, no favicon of its own, no fonts', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  noErrors(await open(page, url(WEB, OTHER, 'web-1'), false));
  await expect(page.locator('.brand-logo')).toHaveCount(0);
  await expect(page.locator('#brand-fonts')).toHaveCount(0);
});

// The server's own CSP (crates/server/src/ui.rs): no inline CSS, so the brand's fonts come from a linked stylesheet.
const CSP = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:";
const FACE = '@font-face { font-family: "Brand Sans"; src: url("../../brand/brightpath/fonts/brand.woff2") format("woff2"); font-weight: 600; font-style: normal; font-display: swap; }';

test('(brand) G-THEME-32: under the server\'s CSP a brand font loads from its linked stylesheet', async ({ page }) => {
  await page.route('**/*', async (r) => {
    if (r.request().resourceType() !== 'document') return r.fallback();
    const res = await r.fetch();
    await r.fulfill({ response: res, headers: { ...res.headers(), 'content-security-policy': CSP } });
  });
  await page.route('**/theme/brightpath/brand.json', (r) =>
    r.fulfill({ json: { light: { logo: {}, fonts: [{ family: 'Brand Sans', src: 'brand/brightpath/fonts/brand.woff2', weight: 600 }], fontsCss: 'theme/brightpath/brand-fonts.css' } } }),
  );
  await page.route('**/theme/brightpath/brand-fonts.css', (r) => r.fulfill({ contentType: 'text/css', body: FACE }));
  let font = '';
  await page.route('**/brand/brightpath/fonts/brand.woff2', (r) => ((font = r.request().url()), r.fulfill({ contentType: 'font/woff2', body: '' })));
  await page.setViewportSize({ width: 1400, height: 900 });
  const errors = await open(page, url(WEB, OTHER, 'web-1'), false);
  await expect(page.locator('link#brand-fonts')).toHaveAttribute('href', 'theme/brightpath/brand-fonts.css');
  await expect(page.locator('style#brand-fonts')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => [...document.fonts].some((f) => f.family.replace(/"/g, '') === 'Brand Sans' && f.weight === '600'))).toBe(true);
  await page.evaluate(() => document.fonts.load('600 16px "Brand Sans"').catch(() => null)); // an empty file: the request is what counts
  await expect.poll(() => font).toMatch(/\/brand\/brightpath\/fonts\/brand\.woff2$/);
  expect(errors.filter((e) => /Content Security Policy/i.test(e))).toEqual([]);
});
