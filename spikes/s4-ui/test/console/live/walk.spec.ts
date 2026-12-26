// Every page of an agency's console, walked as its admin against the real server (bo-console-e2e): each page shows
// its heading and then content or a worded state, never a blank page, a fixture or a bare status. Every call it makes
// answers without a server error, and none goes to a route the server does not have (a 404 there means the console
// reads an endpoint that has not landed). The pages still waiting for their endpoint are exactly the known ones,
// each naming it, so one that lands shows here.
import { expect, test } from '@playwright/test';
import { TENANT_PAGES } from '../console.ts';
import { apiLog, as } from './seeded.ts';

// the agency pages, or cards of the home page, whose endpoint is not on main yet, and the one each names
const WAITING: Record<string, string[]> = {
  home: ['GET /v1/config/modules'],
  theme: ['GET /v1/config/theme'],
  modules: ['GET /v1/config/modules'],
  access: ['GET /v1/config/access'],
};

test('the admin walks every agency page: a heading and content or a worded state, no server error, no missing route', async ({ page }) => {
  const log = apiLog(page);
  const waiting: Record<string, string[]> = {};
  for (const p of TENANT_PAGES) {
    await as(page, 'admin', `#/agency/{agency}/${p}`);
    await page.reload();
    const main = page.locator('main');
    await expect(main.getByRole('heading', { level: 1 }), p).toBeVisible();
    await expect(main.getByRole('status'), p).toHaveCount(0, { timeout: 15_000 });
    // something to read below the heading, never an empty page
    await expect(main.locator('section, table, form, .card, [data-state], [role="alert"]').first(), p).toBeVisible();
    await expect(page.locator('.fixture-banner'), p).toHaveCount(0);
    await expect(main, p).not.toContainText(/\b(500|404|undefined|NaN|\[object Object\])\b/);
    const named = (await main.locator('[data-state="not-connected"]').allInnerTexts()).map((x) => x.match(/(GET|POST|PUT) \/v1\/[\w/{}-]+/)?.[0] ?? '(none named)');
    if (named.length) waiting[p] = named;
  }
  expect(waiting).toEqual(WAITING);
  const broken = log.filter((l) => / (5\d\d|404)$/.test(l));
  expect(broken).toEqual([]);
  // it did read the real server: at least the settings, the draft and the messages
  expect(log).toEqual(expect.arrayContaining(['GET /v1/settings/explain 200', 'GET /v1/settings/draft 200', 'GET /v1/config/messages 200']));
});
