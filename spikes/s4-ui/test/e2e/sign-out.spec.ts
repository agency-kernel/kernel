// G105 in the browser, web and native: the shell's "Sign out" forgets the tab's token, then opens the identity
// provider's end-session page; back on the app, the tab is no longer signed in.
import { test, expect } from '@playwright/test';
import { horizontalOverflow, NATIVE, noErrors, open, url, WEB } from './util.ts';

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

// G-PCC-SIGNOUT: with no end-session URL, sign out lands on the app's own signed-out page: the tenant, client and
// locale kept (the agency's look and language), never the roles nor the token; the page reads no screen document, so a
// missing one cannot blank it. The same page when the address names no tenant (a line, no button), and where the
// server signs people in, "Sign in again" starts that sign-in while the marked page itself starts none.
async function signedOutSetUp(page: any) {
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
    if (doc.kind === 'screen') doc.nav.sign_out = {};
    await route.fulfill({ response: res, json: doc }).catch(() => {});
  });
}

test('G-PCC-SIGNOUT web: sign out with no end-session URL opens the signed-out page in the agency look', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await signedOutSetUp(page);
  const errors = await open(page, url(WEB, PLANNER, 'web-1'), false);
  noErrors(errors);
  await page.getByRole('button', { name: 'Sign out', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'You are signed out.' }), 'G-PCC-SIGNOUT: THE SIGNED-OUT PAGE OPENS').toBeVisible();
  const u = new URL(page.url());
  expect(Object.fromEntries(u.searchParams), 'G-PCC-SIGNOUT: THE TENANT AND LOCALE ARE KEPT, NOTHING ELSE').toEqual({ tenant: 'brightpath', client: 'web-1', locale: 'en', signed_out: '1' });
  expect(u.hash, 'no route').toBe('');
  expect(page.url()).not.toContain('secret-token');
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token')), 'G-PCC-SIGNOUT: TOKEN FORGOTTEN').toBeNull();
  const primary = await page.locator('.app[data-state="signed-out"]').evaluate((el) => getComputedStyle(el).getPropertyValue('--color-brand-primary').trim());
  expect(primary, 'G-PCC-SIGNOUT: THE AGENCY LOOK').not.toBe('');
  // sign-in links only (the testkit's settings): nothing to start, so no button; a line says to use the link again
  await expect(page.getByText('Use the link you were given to sign in again.'), 'G-PCC-SIGNOUT: WITH SIGN-IN LINKS, A LINE AND NO BUTTON').toBeVisible();
  await expect(page.getByRole('link', { name: 'Sign in again' })).toHaveCount(0);
  noErrors(errors);
});

// the signed-out page is never a ready app: open the address, wait for the shell to settle in any state, collect errors
async function openSignedOut(page: any, href: string) {
  const errors: string[] = [];
  page.on('pageerror', (e: Error) => errors.push(`pageerror: ${e.message}`));
  page.on('console', (m: any) => m.type() === 'error' && errors.push(`console: ${m.text()}`));
  await page.goto(href);
  await page.locator('.app[data-state]:not([data-state="loading"])').waitFor({ timeout: 15_000 });
  await page.waitForLoadState('networkidle');
  return errors;
}

test('G-PCC-SIGNOUT web: the signed-out page in French, and an address with no tenant says it opens no app', async ({ page }) => {
  const errors = await openSignedOut(page, `${WEB}/?tenant=brightpath&client=web-1&locale=fr&signed_out=1`);
  await expect(page.getByRole('heading', { name: 'Vous êtes déconnecté.' }), 'G-PCC-SIGNOUT: THE READER’S LANGUAGE').toBeVisible();
  await expect(page.getByText('Utilisez le lien reçu pour vous reconnecter.')).toBeVisible();
  await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
  noErrors(errors);
  const none = await openSignedOut(page, `${WEB}/`);
  await expect(page.getByRole('heading', { name: /does not open an app/ }), 'G-PCC-SIGNOUT: NO TENANT, NO BLANK PAGE').toBeVisible();
  await expect(page.getByRole('link'), 'nowhere to sign in again').toHaveCount(0);
  await expect(page.locator('.app[data-state="error"]')).toHaveCount(0);
  noErrors(none);
});

test('G-PCC-SIGNOUT web: the signed-out page fits at 375, 768 and 1440 px', async ({ page }) => {
  for (const width of [375, 768, 1440]) {
    await page.setViewportSize({ width, height: 800 });
    await openSignedOut(page, `${WEB}/?tenant=brightpath&client=web-1&locale=en&signed_out=1`);
    await expect(page.getByRole('heading', { name: 'You are signed out.' })).toBeVisible();
    const o = await horizontalOverflow(page);
    expect(o.scroll, `G-PCC-SIGNOUT: NO SIDEWAYS SCROLL (${width} px)`).toBe(o.client);
  }
});

// one role and two (rev8 #137: two roles are joined by a `+`, which must stay one in the way back's address)
for (const [who, roles] of [[PLANNER, 'planner'], [{ ...PLANNER, roles: 'finance+planner' }, 'finance%2Bplanner']] as const) {
test(`G-PCC-SIGNOUT web: where the server signs people in, the signed-out page starts no sign-in and Sign in again opens the app (${who.roles})`, async ({ page }) => {
  const authorize: string[] = [];
  await page.route(`${WEB}/signin.json`, (r: any) =>
    r.fulfill({ json: { authorization_endpoint: 'https://idp.example.test/oauth/v2/authorize', token_endpoint: 'https://idp.example.test/oauth/v2/token', client_id: 'web-app', scope: 'openid', redirect_uri: `${WEB}/` } }),
  );
  // the provider signs the person in at once: back to the app with a code, traded for a token
  await page.route('https://idp.example.test/oauth/v2/authorize?*', (r: any) => {
    const u = new URL(r.request().url());
    authorize.push(u.toString());
    const back = new URL(u.searchParams.get('redirect_uri')!);
    back.searchParams.set('state', u.searchParams.get('state')!);
    back.searchParams.set('code', `code-${authorize.length}`);
    return r.fulfill({ status: 302, headers: { location: back.toString() } });
  });
  await page.route('https://idp.example.test/oauth/v2/token', (r: any) =>
    r.fulfill({ json: { access_token: 'provider-token', token_type: 'Bearer' }, headers: { 'access-control-allow-origin': WEB } }),
  );
  await signedOutSetUp(page);
  const errors = await open(page, url(WEB, who, 'web-1'), false);
  await page.getByRole('button', { name: 'Sign out', exact: true }).click();
  await page.waitForLoadState('networkidle');
  await expect(page.getByRole('heading', { name: 'You are signed out.' }), 'G-PCC-SIGNOUT: THE SIGNED-OUT PAGE STAYS WHERE THE SERVER SIGNS PEOPLE IN').toBeVisible();
  expect(authorize, 'G-PCC-SIGNOUT: THE SIGNED-OUT PAGE STARTS NO SIGN-IN').toHaveLength(0);
  expect(page.url(), 'the roles are not in the signed-out address').not.toContain('roles=');
  const again = page.getByRole('link', { name: 'Sign in again' });
  const wall = who.roles.includes('+') ? 'G-PCC-SIGNOUT: TWO ROLES STAY TWO IN THE WAY BACK' : 'G-PCC-SIGNOUT: THE WAY BACK HAS THE ROLES';
  await expect(again, wall).toHaveAttribute('href', `/?tenant=brightpath&client=web-1&locale=en&roles=${roles}`);
  await page.keyboard.press('Tab');
  await expect(again, 'the sign-in link takes the keyboard').toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.locator('.app[data-state="ready"]'), 'G-PCC-SIGNOUT: SIGN IN AGAIN OPENS THE APP').toBeVisible({ timeout: 15_000 });
  expect(new URL(page.url()).searchParams.get('roles'), 'G-PCC-SIGNOUT: THE ROLES COME BACK AS THEY WERE').toBe(who.roles);
  expect(authorize).toHaveLength(1);
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token'))).toBe('provider-token');
  expect(await page.evaluate(() => sessionStorage.getItem('s4.way_back')), 'the way back is spent').toBeNull();
  noErrors(errors);
});
}
