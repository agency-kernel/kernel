// Planning (step 14, timed cut), E5: the sessions calendar in month and week views against the real kernel API. A
// weekly session at 17:00 Paris either side of the DST change (28 March 2027) shows once a week at 17:00 in both
// views, whatever the reader's zone; an item opens the session's detail. Closed days are step 7, outside the cut.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const T = 'oakridge-tutoring';
const seeded = (): Seeded[string] => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[T];
const shot = (page: Page, name: string) => page.screenshot({ path: new URL(`../shots/planning-${name}.png`, import.meta.url).pathname, fullPage: true });

// The reader is far from Paris: the wall time shown is the session's own, never the device's.
test.use({ timezoneId: 'America/New_York', viewport: { width: 1400, height: 900 } });

async function open(page: Page, day: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(`/?tenant=${T}&roles=coordinator&client=web-1&locale=en&token=${seeded().tokens.planner}#/page.calendar?day=${day}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}
const cal = (page: Page) => page.locator('[data-node="calendar"]');
const item = (page: Page, key: string) => cal(page).locator(`[data-row="${seeded().ids[key]}"]`);

test('E5: month and week, one entry per session across the DST change, an item opens the detail', async ({ page }) => {
  const errors = await open(page, '2027-03-01');
  await expect(cal(page)).toHaveAttribute('data-view', 'month');
  for (const [key, day] of [['s_dst.0', '2027-03-23'], ['s_dst.1', '2027-03-30']]) {
    await expect(item(page, key)).toHaveCount(1);
    await expect(item(page, key)).toHaveText('17:00 Physics');
    await expect(cal(page).locator(`[data-day="${day}"] [data-row="${seeded().ids[key]}"]`)).toHaveCount(1);
  }
  await shot(page, 'calendar-month-dst');
  await cal(page).getByRole('button', { name: 'Week' }).click();
  await expect(cal(page)).toHaveAttribute('data-view', 'week');
  // From the week of 1 March to the week of the change.
  for (let i = 0; i < 4; i++) await cal(page).getByRole('button', { name: 'Next' }).click();
  await expect(cal(page).locator('.cal-cell')).toHaveCount(7);
  await expect(cal(page).locator('.cal-cell').first()).toHaveAttribute('data-day', '2027-03-29');
  await expect(item(page, 's_dst.1')).toHaveText('17:00 Physics');
  await shot(page, 'calendar-week-dst');
  await item(page, 's_dst.1').click();
  const drawer = page.getByRole('dialog', { name: 'Session' });
  await expect(drawer.locator('[data-node="detail"]')).toContainText('Physics');
  expect(errors).toEqual([]);
});
