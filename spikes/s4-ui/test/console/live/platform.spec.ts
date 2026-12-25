// The platform console reached with an agency's token: the server refuses, the page shows it and no list.
// The operator's own walk waits for the seeded server to sign operator tokens (gap filed by boui).
import { expect, test } from '@playwright/test';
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
