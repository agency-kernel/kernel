// The platform console reached with an agency's token: the server refuses, the page shows it and no list.
// The operator's own walk waits for the seeded server to sign operator tokens (gap filed by boui).
import { expect, test } from '@playwright/test';
import { PLATFORM_PAGES } from '../console.ts';
import { apiLog, as } from './seeded.ts';

test("an agency admin's token on Support & team: refused by the server, no operator listed", async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/platform/support');
  const team = page.locator('[data-section="team"]');
  await expect(team.getByRole('alert')).toBeVisible();
  await expect(team.locator('tbody tr')).toHaveCount(0);
  expect(log.find((l) => l.startsWith('GET /v1/platform/operators'))).toMatch(/ (401|403|404)$/);
});

test("an agency admin's token on the platform's Connections: refused by the server, no agency listed", async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/platform/connections');
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(page.locator('[data-section="health"]')).toHaveCount(0);
  expect(log.find((l) => l.startsWith('GET /v1/platform/connections'))).toMatch(/ (401|403|404)$/);
});

test("an agency admin's token walks every platform page: each is refused in words, nothing listed, no server error", async ({ page }) => {
  const log = apiLog(page);
  for (const p of PLATFORM_PAGES) {
    await as(page, 'admin', `#/platform/${p}`);
    await page.reload();
    const main = page.locator('main');
    await expect(main.getByRole('heading', { level: 1 }), p).toBeVisible();
    await expect(main.getByRole('status'), p).toHaveCount(0, { timeout: 15_000 });
    // every platform page reads the server now: refused, never "not connected"
    await expect(main.getByRole('alert').first(), p).toBeVisible();
    await expect(main.locator('[data-state="not-connected"]'), p).toHaveCount(0);
    // in words: this server, started without an operator sign-in, opens no platform route (route.not_found)
    for (const a of await main.getByRole('alert').all()) await expect(a, p).toHaveText('This server does not offer this page to your sign-in.');
    // no row of data: a card may stand as a frame around its own refusal
    await expect(main.locator('tbody tr, [data-pack], [data-card="agencies"]'), p).toHaveCount(0);
  }
  expect(log.filter((l) => / 5\d\d$/.test(l))).toEqual([]);
  // the pages asked the server, and it said no to every platform read
  const platform = log.filter((l) => l.includes(' /v1/platform/'));
  expect(platform.length).toBeGreaterThan(PLATFORM_PAGES.length);
  expect(platform.filter((l) => !/ (401|403|404)$/.test(l))).toEqual([]);
});
