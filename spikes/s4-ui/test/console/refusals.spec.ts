import { expect, test } from '@playwright/test';
import { LIVE, open } from './console.ts';

// What the walk against the real server found (live/agency.spec.ts): a refusal read "Could not load this page: 403".
for (const [status, words] of [
  [403, "Your role can't see this."],
  [401, "Your sign-in isn't accepted here. Sign in again with the account this console needs."],
] as const)
  test(`product build: a ${status} reads in plain words, on the page and on home`, async ({ page }) => {
    await page.route('**/v1/settings/**', (r) => r.fulfill({ status, json: { reason: 'access.forbidden' } }));
    // home also reads the messages not sent and the agency's log
    for (const path of ['**/v1/messages/failed', '**/v1/audit']) await page.route(path, (r) => r.fulfill({ status, json: { reason: 'access.forbidden' } }));
    await open(page, LIVE, '#/agency/a-1/settings', 1280);
    await expect(page.locator('main').getByRole('alert')).toHaveText(words);
    await open(page, LIVE, '#/agency/a-1/home', 1280);
    for (const a of await page.locator('main').getByRole('alert').all()) await expect(a).toHaveText(words);
    await expect(page.locator('main')).not.toContainText(String(status));
  });

test('product build: any other failure keeps its status', async ({ page }) => {
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ status: 500, body: 'boom' }));
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
  await expect(page.locator('main').getByRole('alert')).toHaveText('Could not load this page: 500');
});

test('product build: a server without the draft route: home says the console does not read it, not that it is missing', async ({ page }) => {
  await open(page, LIVE, '#/agency/a-1/home', 1280);
  await expect(page.locator('[data-state="not-wired"]')).toHaveText('Not connected: this console does not read GET /v1/settings/draft yet.');
});

// What the walk of the platform pages against the real server found (live/platform.spec.ts): a server started without
// an operator sign-in opens no platform route, and each page read "Could not load this page: 404".
test('product build: a route the server does not open (route.not_found) reads in plain words, a bare 404 keeps its status', async ({ page }) => {
  await page.route('**/v1/platform/values', (r) => r.fulfill({ status: 404, json: { code: 'route.not_found', params: {}, status: 404 } }));
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ status: 404, body: 'gone' }));
  await open(page, LIVE, '#/platform/limits', 1280);
  await expect(page.locator('main').getByRole('alert')).toHaveText('This server does not offer this page to your sign-in.');
  await page.goto('about:blank');
  await open(page, LIVE, '#/platform/agencies', 1280);
  await expect(page.locator('main').getByRole('alert')).toHaveText('Could not load this page: 404');
});
