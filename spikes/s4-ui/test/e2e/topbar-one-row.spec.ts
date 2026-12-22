// G-PCC-PW6: at 1280 px a long page title no longer wraps the shell's top bar to two rows (search and bell dropping
// under it). The bar stays one row; the title gives way, cut with an ellipsis, its full text kept for the pointer.
// G-RESP-1 (below): what does not fit beside the title wraps, never past the window's edge.
import { expect, test } from '@playwright/test';
import { horizontalOverflow, noErrors, open, url, WEB } from './util.ts';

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

// G-RESP-1: a full bar (scheme switch, search, bell, sign-out, three quick actions) beside a long title never runs
// past the window's edge, from a medium window up: what does not fit wraps to a next row; where it all fits it
// stays one row.
const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.home' };
for (const [width, rows] of [[768, 1], [1000, 2], [1199, 1]] as const)
  test(`G-RESP-1 web: at ${width} px a full top bar stays inside the window (${rows} row${rows > 1 ? 's' : ''})`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.route('**/docs/northwind-care/web-1/**/*.json', async (route) => {
      const res = await route.fetch();
      const doc = await res.json();
      const qa = doc.nav.quick_actions[0];
      const labels = ['Report an incident', 'Plan a new visit', 'Add a carer'];
      const nav = { ...doc.nav, scheme_switch: true, sign_out: {}, quick_actions: labels.map((label) => ({ ...qa, label })) };
      await route.fulfill({ response: res, json: { ...doc, title: LONG, nav } });
    });
    noErrors(await open(page, url(WEB, COORD, 'web-1'), false));
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'G-RESP-1: NO SIDEWAYS SCROLL').toBe(o.client);
    const bar = page.getByRole('banner');
    const edge = await bar.evaluate((el) => {
      const r = el.getBoundingClientRect();
      return { right: Math.max(...[...el.children].map((c) => c.getBoundingClientRect().right)), barRight: r.right, rows: new Set([...el.children].map((c) => { const b = c.getBoundingClientRect(); return Math.round((b.top + b.bottom) / 2); })).size };
    });
    expect(edge.right, 'G-RESP-1: EVERY CONTROL INSIDE THE BAR').toBeLessThanOrEqual(edge.barRight + 0.5);
    expect(edge.rows, 'G-RESP-1: ONE ROW WHERE IT FITS').toBe(rows);
    await expect(bar.getByRole('link', { name: /Inbox/ })).toBeInViewport();
  });
