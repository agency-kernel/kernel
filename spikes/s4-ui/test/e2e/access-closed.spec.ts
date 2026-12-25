// p-access-closed-page, web and the phone app: a person whose access is closed (the kernel answers every call of theirs
// 403 `identity.access_closed`, k-access-end) sees one page that says so, with Sign out only, at every address they
// open; nothing of the app is drawn. Another refusal is not this page. The server here is the test's own (page.route);
// the kernel's side is crates/server/tests/access_closed.rs.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, url, WEB } from './util.ts';

const AT = { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.sessions' };
const OTHER = { ...AT, route: 'page.home' };
const LINE = 'Your access is closed. If this is a mistake, contact the people who gave you access.';

/** Every call refused with `code`; the calls made are counted. */
async function refusing(page: Page, code: string) {
  const calls: string[] = [];
  await page.route('**/v1/**', (route) => {
    calls.push(new URL(route.request().url()).pathname);
    return route.fulfill({ status: 403, json: { code, message: 'refused' } });
  });
  return calls;
}

for (const [kind, base, client, closed, ready] of [
  ['web', WEB, 'web-1', '.app[data-state="access-closed"]', '.app[data-state="ready"]'],
  ['native', NATIVE, 'native-1.4', '[data-testid="state-access-closed"]', '[data-testid="state-ready"]'],
] as const) {
  test(`${kind}: a closed access sees one page that says so, at every address, with Sign out only`, async ({ page }) => {
    const calls = await refusing(page, 'identity.access_closed');
    for (const at of [AT, OTHER]) {
      await page.goto(url(base, at, client));
      await expect(page.locator(closed), `${kind}: THE CLOSED PAGE SHOWS (${at.route})`).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText(LINE)).toBeVisible();
      await expect(page.locator(ready), `${kind}: NOTHING OF THE APP IS DRAWN`).toHaveCount(0);
      await expect(page.getByRole('navigation'), `${kind}: NO NAVIGATION`).toHaveCount(0);
      await expect(page.getByRole('button'), `${kind}: SIGN OUT IS THE ONLY BUTTON`).toHaveText(['Sign out']);
    }
    expect(calls.length, 'the app asked the server').toBeGreaterThan(0);
    // Sign out leaves (web: the app's signed-out page; the phone app: its start, without the tenant)
    await page.getByRole('button', { name: 'Sign out' }).click();
    if (kind === 'web') await expect(page.locator('.app[data-state="signed-out"]'), 'web: SIGN OUT LEAVES').toBeVisible();
    else await page.waitForURL((u) => !u.search.includes('tenant='), { timeout: 10_000 });
    await expect(page.locator(closed)).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

  test(`${kind}: another refusal is not the closed page`, async ({ page }) => {
    await refusing(page, 'auth.forbidden');
    await page.goto(url(base, AT, client));
    await page.locator(`${ready}, .app[data-state="error"], [data-testid="state-error"]`).first().waitFor({ timeout: 15_000 });
    await page.waitForTimeout(500);
    await expect(page.locator(closed), `${kind}: ONLY identity.access_closed CLOSES THE APP`).toHaveCount(0);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
}
