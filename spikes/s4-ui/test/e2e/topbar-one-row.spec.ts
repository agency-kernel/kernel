// G-PCC-PW6: at 1280 px a long page title no longer wraps the shell's top bar to two rows (search and bell dropping
// under it). The bar stays one row; the title gives way, cut with an ellipsis, its full text kept for the pointer.
import { expect, test } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };
const LONG = 'Planning of the school holidays and the support sessions of every site for the whole year';

test('G-PCC-PW6 web: at 1280 px a long title keeps the top bar on one row', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  // the page's document, with a long title
  await page.route('**/docs/northwind-care/web-1/**/*.json', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    await route.fulfill({ response: res, json: { ...doc, title: LONG } });
  });
  noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
  const bar = page.getByRole('banner');
  const title = bar.getByRole('heading', { level: 1 });
  await expect(title).toHaveText(LONG);
  const bell = bar.getByRole('link', { name: /Inbox/ });
  await expect(bell).toBeVisible();
  const t = (await title.boundingBox())!;
  const b = (await bell.boundingBox())!;
  // one row: the bell sits beside the title, not under it
  expect(b.y, 'G-PCC-PW6: TOP BAR STAYS ONE ROW').toBeLessThan(t.y + t.height);
  // the title gives way and keeps its full text for the pointer
  await expect(title).toHaveAttribute('title', LONG);
});
