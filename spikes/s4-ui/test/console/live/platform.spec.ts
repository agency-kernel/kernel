// The platform console against the real server: its own people (seed.json `operators`) walk every page, and an
// agency's token is refused as a production server refuses it.
import { expect, test, type Page } from '@playwright/test';
import { PLATFORM_PAGES } from '../console.ts';
import { apiLog, as, asOperator, type Operator } from './seeded.ts';

const OPERATORS: Operator[] = ['platform_admin', 'support', 'read_only'];
const REFUSED = "Your sign-in isn't accepted here. Sign in again with the account this console needs.";
const main = (page: Page) => page.locator('main');
const settled = (page: Page, p: string) => expect(main(page).getByRole('status'), p).toHaveCount(0, { timeout: 15_000 });

test("an agency admin's token on Support & team: refused by the server, no operator listed", async ({ page }) => {
  const log = apiLog(page);
  await as(page, 'admin', '#/platform/support');
  const team = page.locator('[data-section="team"]');
  await expect(team.getByRole('alert')).toBeVisible();
  await expect(team.locator('tbody tr')).toHaveCount(0);
  expect(log.find((l) => l.startsWith('GET /v1/platform/operators'))).toBe('GET /v1/platform/operators 401');
});

test("an agency admin's token walks every platform page: each is refused in words, nothing listed, no server error", async ({ page }) => {
  const log = apiLog(page);
  for (const p of PLATFORM_PAGES) {
    await as(page, 'admin', `#/platform/${p}`);
    await page.reload();
    await expect(main(page).getByRole('heading', { level: 1 }), p).toBeVisible();
    await settled(page, p);
    await expect(main(page).getByRole('alert').first(), p).toBeVisible();
    await expect(main(page).locator('[data-state="not-connected"]'), p).toHaveCount(0);
    // the operators' door is open on this server: an agency's token is not a sign-in to it (401)
    for (const a of await main(page).getByRole('alert').all()) await expect(a, p).toHaveText(REFUSED);
    // no row of data: a card may stand as a frame around its own refusal
    await expect(main(page).locator('tbody tr, [data-pack], [data-card="agencies"]'), p).toHaveCount(0);
  }
  const platform = log.filter((l) => l.includes(' /v1/platform/'));
  expect(platform.length).toBeGreaterThan(PLATFORM_PAGES.length);
  expect(log.filter((l) => !/ 401$/.test(l)), 'A PLATFORM READ ANSWERED AN AGENCY TOKEN').toEqual([]);
});

for (const who of OPERATORS) {
  test(`${who} walks every platform page: each shows what the server holds, and asks only the platform's routes`, async ({ page }) => {
    const log = apiLog(page);
    for (const p of PLATFORM_PAGES) {
      await asOperator(page, who, `#/platform/${p}`);
      await page.reload();
      await expect(main(page).getByRole('heading', { level: 1 }), p).toBeVisible();
      await settled(page, p);
      await expect(main(page).getByRole('alert'), p).toHaveCount(0);
      await expect(main(page).locator('[data-state="not-connected"]'), p).toHaveCount(0);
    }
    // what the seeded server holds: its agencies, the platform's limits and its three operators
    await asOperator(page, who, '#/platform/agencies');
    await expect(main(page).locator('tbody tr').first()).toBeVisible();
    await asOperator(page, who, '#/platform/support');
    await expect(page.locator('[data-section="team"] tbody tr')).toHaveCount(OPERATORS.length);
    expect(log.filter((l) => !/^GET \/v1\/platform\/\S+ 200$/.test(l)), 'A CALL OUTSIDE THE PLATFORM, OR ONE REFUSED').toEqual([]);
  });
}

for (const who of OPERATORS) {
  const admin = who === 'platform_admin';
  test(`${who}: ${admin ? 'may add an agency, or suspend one' : 'no way to add an agency or suspend one'}`, async ({ page }) => {
    await asOperator(page, who, '#/platform/agencies');
    await expect(main(page).locator('tbody tr').first()).toBeVisible();
    // the team is read first: who may change is the server's own answer (operators.cedar)
    await expect(page.locator('[data-add-agency]').getByRole('button', { name: 'Add an agency' })).toHaveCount(admin ? 1 : 0);
    await expect(main(page).locator('tbody tr').first().getByRole('button')).toHaveCount(admin ? 1 : 0);
  });
}

// last: the agency it adds stays on the server, for the tests that follow it in a later run of this file only
test('platform_admin adds an agency: the server answers its invitation, and the agency is on its list after a reload', async ({ page }) => {
  const log = apiLog(page);
  await asOperator(page, 'platform_admin', '#/platform/agencies');
  const add = page.locator('[data-add-agency]');
  const name = `Live agency ${Date.now()}`;
  await add.getByRole('button', { name: 'Add an agency' }).click();
  await add.getByLabel('Name').fill(name);
  await add.getByLabel('Environment').selectOption('staging');
  await add.getByLabel("Its first administrator's email").fill('first@example.test');
  await add.getByLabel('Reason').fill('Live walk');
  await add.getByRole('button', { name: 'Add the agency' }).click();
  await expect(add.getByRole('status')).toContainText(`${name} is added.`);
  await expect(add.getByRole('status'), 'NO INVITATION TO HAND ON').toContainText('Hand these to first@example.test');
  expect(log).toContain('POST /v1/platform/tenants 201');
  await page.reload();
  await expect(main(page).locator('tbody tr', { hasText: name })).toContainText('Staging');
});
