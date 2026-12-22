// The installable phone app (f-phone-app; measured in spikes/phone-app/RESULTS.md): at phone size, the tenant's
// manifest is linked and meets the install criteria, the service worker takes the page and opens it offline, a launch
// at the manifest's start address opens the tenant's app with the selection kept on the device, and the token is
// never kept there. Service workers are blocked for the other specs (playwright.config.ts) and allowed here.
import { expect, test, type Page } from '@playwright/test';

const WEB = 'http://localhost:47301';
const TENANT = 'oakridge-tutoring';
const SIGN_IN = `${WEB}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#token=install-probe`;

test.use({ serviceWorkers: 'allow', viewport: { width: 412, height: 915 }, isMobile: true, hasTouch: true });

const state = (page: Page) => page.locator('.app[data-state]').getAttribute('data-state');
const ready = (page: Page) => page.waitForSelector('.app[data-state="ready"]', { timeout: 20_000 });

// What a browser asks of a manifest before it installs a standalone app. Chromium's own report
// (Page.getInstallabilityErrors) answers nothing even for a broken manifest (the spike), so the criteria are here.
function criteria(m: any): string[] {
  const sizes = (m.icons ?? []).flatMap((i: any) => String(i.sizes ?? '').split(' '));
  return [
    !(m.name || m.short_name) && 'no-name',
    !sizes.includes('192x192') && 'no-192-icon',
    !sizes.includes('512x512') && 'no-512-icon',
    !m.start_url && 'no-start-url',
    !['standalone', 'fullscreen', 'minimal-ui'].includes(m.display) && 'display-not-app',
  ].filter(Boolean) as string[];
}

test('the criteria check can fail', () => {
  expect(criteria({ name: 'x', start_url: '.', icons: [], display: 'browser' })).toEqual(['no-192-icon', 'no-512-icon', 'display-not-app']);
});

test("the tenant's manifest is linked, meets the install criteria and starts the tenant's app", async ({ page }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  const href = await page.locator('link[rel="manifest"]').getAttribute('href');
  expect(href).toBe(`./theme/${TENANT}/app.webmanifest`);
  const url = new URL(href!, page.url()).href;
  const m = await (await page.request.get(url)).json();
  expect(criteria(m)).toEqual([]);
  expect(m.name).toBe('Oakridge Tutoring'); // tenant.yaml, not code
  expect(new URL(m.start_url, url).href).toBe(`${WEB}/?tenant=${TENANT}`);
  expect(new URL(m.scope, url).href).toBe(`${WEB}/`);
  for (const i of m.icons.filter((i: any) => i.type === 'image/png')) {
    const r = await page.request.get(new URL(i.src, url).href);
    expect(r.headers()['content-type']).toContain('image/png');
    const [w] = i.sizes.split('x').map(Number);
    expect((await r.body()).readUInt32BE(16)).toBe(w); // the PNG's own width
  }
  await expect(page.locator('link[rel="apple-touch-icon"]')).toHaveAttribute('href', `./theme/${TENANT}/app-icon-192.png`);
});

test('the service worker takes the page and the app opens offline', async ({ page, context }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  await page.evaluate(() => navigator.serviceWorker.ready);
  await page.reload();
  await ready(page);
  expect(await page.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);
  await context.setOffline(true);
  await page.reload();
  await ready(page);
  expect(await page.locator('.app').getAttribute('data-pattern')).toBe('bottom-tabs');
});

test('a launch at the start address opens the app with the kept selection; the token stays with the tab', async ({ page, context }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain('install-probe');
  // a home-screen launch: a new page at the manifest's start address, no roles, no token
  const launch = await context.newPage();
  await launch.goto(`${WEB}/?tenant=${TENANT}`);
  await ready(launch);
  expect(await launch.locator('.app').getAttribute('data-page')).toBe('page.sessions'); // the tutor's home
  expect(await launch.evaluate(() => Object.values(sessionStorage).includes('install-probe'))).toBe(false);
});

test('another tenant in the address does not take the kept selection', async ({ page, context }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  const other = await context.newPage();
  await other.goto(`${WEB}/?tenant=northwind-care`);
  await other.waitForSelector('.app[data-state]', { timeout: 20_000 });
  expect(await state(other)).toBe('error'); // no roles for that tenant: nothing borrowed from oakridge's tutor
});

test('offline with no kept page: the offline page', async ({ page, context }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  await page.evaluate(() => navigator.serviceWorker.ready);
  // the kept page gone (as on a device whose cache was cleared): only the offline page is left to answer
  await page.evaluate(async () => {
    for (const k of await caches.keys()) await (await caches.open(k)).delete(new URL('./index.html', location.href).href);
  });
  await context.setOffline(true);
  await page.reload();
  await expect(page.locator('h1').first()).toHaveText('No connection');
});
test('a request that carries a token is never kept on the device', async ({ page }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  await page.evaluate(() => navigator.serviceWorker.ready);
  await page.reload();
  await ready(page);
  const kept = await page.evaluate(async () => {
    // the same config file twice: once plain (kept: the check can see a kept copy), once with a token (never kept)
    await fetch('./clients.json?probe=plain');
    await fetch('./clients.json?probe=token', { headers: { Authorization: 'Bearer install-probe' } });
    await new Promise((r) => setTimeout(r, 300)); // the worker stores after it answers
    const urls: string[] = [];
    for (const k of await caches.keys()) for (const r of await (await caches.open(k)).keys()) urls.push(r.url);
    return urls.filter((u) => u.includes('probe='));
  });
  expect(kept.some((u) => u.includes('probe=plain'))).toBe(true);
  expect(kept.filter((u) => u.includes('probe=token'))).toEqual([]);
});

test("another app's page under the scope never replaces the kept page", async ({ page, context }) => {
  await page.goto(SIGN_IN);
  await ready(page);
  await page.evaluate(() => navigator.serviceWorker.ready);
  await page.reload();
  await ready(page);
  // another app the server serves under the same folder (the usager app at native/), with files of its own
  await context.route(`${WEB}/native/**`, (route) => route.fulfill({ status: 200, contentType: 'text/html', body: '<!doctype html><title>native</title><script src="./assets/other.js"></script>' }));
  const other = await context.newPage();
  await other.goto(`${WEB}/native/`);
  await other.waitForTimeout(500); // the worker would keep a page after it answers
  await context.setOffline(true);
  const launch = await context.newPage();
  await launch.goto(`${WEB}/?tenant=${TENANT}`);
  await ready(launch);
  expect(await launch.locator('.app').getAttribute('data-pattern')).toBe('bottom-tabs');
});
