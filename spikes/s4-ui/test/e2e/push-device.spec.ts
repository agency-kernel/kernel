// k-push-register in both apps: with a push service in place, the app registers this device for the person signed in and
// takes it away at sign-out; with none, nothing is sent. The push service here is a stand-in: no real one is called.
import { test, expect, type Page, type Route } from '@playwright/test';
import { NATIVE, open, url, WEB } from './util';

const PLANNER = { tenant: 'brightpath', roles: 'planner', route: 'page.learners' };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, withPush: boolean, signedIn = true): Promise<string[]> {
  const said: string[] = [];
  await page.addInitScript(([push, token]) => {
    if (token) sessionStorage.setItem('s4.token', 'secret-token');
    if (push) (globalThis as any).__s4push = { platform: 'web', token: async () => 'push-token', forget: async () => void ((globalThis as any).__given = ((globalThis as any).__given ?? 0) + 1) };
  }, [withPush, signedIn]);
  await page.route('**/docs/**', async (route) => {
    const res = await route.fetch().catch(() => null);
    const doc = res && (await res.json().catch(() => null));
    if (!res || !doc) return;
    if (doc.kind === 'screen') doc.nav.sign_out = {};
    await route.fulfill({ response: res, json: doc }).catch(() => {});
  });
  await page.route('**/data/*.json', async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...(await res.json()), api: 'records' } });
  });
  await page.route('**/v1/**', (route) => {
    const r = route.request();
    const path = new URL(r.url()).pathname;
    if (path.startsWith('/v1/me/devices/')) {
      said.push(`${r.method()} ${path.split('/').pop()} ${r.postData() ?? ''} ${r.headers().authorization}`);
      return json(route, 200, []);
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return said;
}

test('push device web: registered for the person signed in, taken away at sign-out', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const said = await setUp(page, true);
  await open(page, url(WEB, PLANNER, 'web-1'), false);
  await expect.poll(() => said.length, 'THE DEVICE IS NOT REGISTERED').toBe(1);
  const [, id] = /^PUT ([0-9a-f-]{36}) \{"token":"push-token","platform":"web"\} Bearer secret-token$/.exec(said[0]) ?? [];
  expect(id, said[0]).toBeTruthy();
  await page.getByRole('button', { name: 'Sign out', exact: true }).click();
  await expect.poll(() => said.some((x) => x === `DELETE ${id}  Bearer secret-token`), 'THE SIGN-OUT BUTTON LEAVES THE DEVICE REGISTERED').toBe(true);
});

test('push device web: with no push service, nothing is sent', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const said = await setUp(page, false);
  await open(page, url(WEB, PLANNER, 'web-1'), false);
  await page.getByRole('button', { name: 'Sign out', exact: true }).click();
  await page.waitForLoadState();
  expect(said).toEqual([]);
});

// a public page (a sign-up) is read by nobody known; the native build served here has no sign-in at all
for (const [name, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const)
  test(`push device ${name}: while nobody is signed in, nothing is sent`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const said = await setUp(page, true, false);
    await open(page, url(base, PLANNER, client), name === 'native');
    await expect(page.getByRole('main')).toBeVisible();
    await page.waitForTimeout(500);
    expect(said, `A DEVICE IS REGISTERED FOR NOBODY, ${name}`).toEqual([]);
  });

test('push device web: a token that could not be given back at sign-out is given back at the next start', async ({ page }) => {
  const said = await setUp(page, true, false);
  await page.addInitScript(() => localStorage.setItem('s4.push.owner', '-')); // as a sign-out without network leaves it
  await open(page, url(WEB, PLANNER, 'web-1'), false);
  await expect.poll(() => page.evaluate(() => [(globalThis as any).__given, localStorage.getItem('s4.push.owner')]), 'THE TOKEN OF WHO LEFT LIVES ON').toEqual([1, null]);
  expect(said).toEqual([]);
});
