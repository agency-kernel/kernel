// p-access-closed-page part 2, against the real kernel (seed-closed.json): a suspended guardian and an archived tutor
// (k-access-end: the tutoring pack closes access on `suspended` and `archived`) open the web app and get the closed
// page at every address they type, and no call of theirs succeeds; an active tutor of the same agency never sees it.
// The app's documents are the tutoring fixture's tutor pages: the server decides from the token, not the page.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

const seeded = () => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))['closed-access'];
const at = (route: string) => `/?tenant=oakridge-tutoring&roles=tutor&client=web-1&locale=en#/${route}`;

/** The answers of the server to the page's calls, as status and path. */
function answers(page: Page) {
  const seen: { status: number; path: string }[] = [];
  page.on('response', (r) => {
    const u = new URL(r.url());
    if (u.pathname.startsWith('/v1/')) seen.push({ status: r.status(), path: u.pathname });
  });
  return seen;
}

for (const [who, name] of [['guardian', 'a suspended guardian'], ['tutor', 'an archived tutor']] as const)
  test(`${name} gets the closed page at every address, and no call succeeds`, async ({ page }) => {
    await signIn(page, seeded().tokens[who]);
    const seen = answers(page);
    for (const route of ['page.sessions', 'page.home', 'page.learners']) {
      await page.goto(at(route));
      await expect(page.locator('.app[data-state="access-closed"]'), `${who}: THE CLOSED PAGE SHOWS (${route})`).toBeVisible({ timeout: 20_000 });
      await expect(page.locator('.app[data-state="ready"]')).toHaveCount(0);
    }
    expect(seen.length, 'the app asked the server').toBeGreaterThan(0);
    expect(seen.filter((a) => a.status < 400), `${who}: NO CALL SUCCEEDS`).toEqual([]);
  });

test('an active tutor of the same agency never sees the closed page', async ({ page }) => {
  await signIn(page, seeded().tokens.open_tutor);
  const seen = answers(page);
  await page.goto(at('page.sessions'));
  await page.locator('.app[data-state="ready"]').waitFor({ timeout: 20_000 });
  await page.waitForTimeout(500);
  await expect(page.locator('.app[data-state="access-closed"]'), 'AN OPEN ACCESS IS NOT CLOSED').toHaveCount(0);
  expect(seen.some((a) => a.status < 400), 'the active tutor reads').toBe(true);
});
