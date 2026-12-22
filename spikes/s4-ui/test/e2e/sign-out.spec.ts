// G105 in the browser, web and native: the shell's "Sign out" forgets the tab's token, then opens the identity
// provider's end-session page; back on the app, the tab is no longer signed in.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const PLANNER = { tenant: 'brightpath', roles: 'planner', route: 'page.learners' };
const END = 'https://idp.example.test/oidc/v1/end_session';
const KEPT = 's4.web.selection'; // the selection the web app keeps on the device (web/src/install.ts, f-phone-app)

// the app origin's device storage, read from a file of the app that runs no app code (the app itself would keep the
// selection of its address again)
async function keptSelection(page: any, base: string) {
  await page.goto(`${base}/clients.json`);
  return page.evaluate((k: string) => localStorage.getItem(k), KEPT);
}

async function setUp(page: any) {
  // a signed-in tab: the token is in this tab's storage once (a later load must not put it back)
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('seeded')) {
      sessionStorage.setItem('seeded', '1');
      sessionStorage.setItem('s4.token', 'secret-token');
    }
  });
  await page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch().catch(() => null);
    const doc = res && (await res.json().catch(() => null));
    if (!res || !doc) return;
    if (doc.kind === 'screen') doc.nav.sign_out = { end_session: END };
    await route.fulfill({ response: res, json: doc }).catch(() => {});
  });
  await page.route('https://idp.example.test/**', (route: any) => route.fulfill({ status: 200, contentType: 'text/html', body: '<p>Signed out at the provider</p>' }));
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`G105 ${kind}: Sign out forgets the token and opens the end-session page`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await setUp(page);
    noErrors(await open(page, url(base, PLANNER, client), kind === 'native'));
    expect(await page.evaluate(() => sessionStorage.getItem('s4.token'))).toBe('secret-token');
    if (kind === 'web') expect(await page.evaluate((k) => localStorage.getItem(k), KEPT), 'G105 web: SELECTION KEPT BEFORE').not.toBeNull();
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(page.getByText('Signed out at the provider'), `G105 ${kind}: END SESSION OPENED`).toBeVisible();
    expect(page.url()).toBe(END);
    if (kind === 'web') expect(await keptSelection(page, base), 'G105 web: KEPT SELECTION FORGOTTEN').toBeNull();
    await page.goto(url(base, PLANNER, client));
    expect(await page.evaluate(() => sessionStorage.getItem('s4.token')), `G105 ${kind}: TOKEN FORGOTTEN`).toBeNull();
  });
}

// G-PCM2-MENU: at the compact size sign out is an item of the user menu, and it signs out the same way.
test('G105 web compact: Sign out from the user menu forgets the token and opens the end-session page', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await setUp(page);
  noErrors(await open(page, url(WEB, PLANNER, 'web-1'), false));
  await expect(page.locator('header.top').getByRole('button', { name: 'Sign out', exact: true })).toHaveCount(0);
  await page.getByRole('button', { name: 'Account' }).click();
  const item = page.getByRole('menu', { name: 'Account' }).getByRole('menuitem', { name: 'Sign out' });
  await expect(item, 'G105 web compact: THE USER MENU HOLDS SIGN OUT').toBeVisible();
  expect(await page.evaluate((k) => localStorage.getItem(k), KEPT), 'G105 web compact: SELECTION KEPT BEFORE').not.toBeNull();
  await item.click();
  await expect(page.getByText('Signed out at the provider'), 'G105 web compact: THE MENU SIGNS OUT').toBeVisible();
  expect(page.url()).toBe(END);
  expect(await keptSelection(page, WEB), 'G105 web compact: KEPT SELECTION FORGOTTEN').toBeNull();
  await page.goto(url(WEB, PLANNER, 'web-1'));
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token')), 'G105 web compact: TOKEN FORGOTTEN').toBeNull();
});
