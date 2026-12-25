// The invited person joins the platform team from the link of an approved invitation (ADR 029 item 1):
// POST /v1/platform/operator-requests/{id}/join, outside the console's menu, with no X-Tenant. The product build
// against a mocked endpoint, then the fixtures build.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const at = '#/platform/join/r-live';
type Ask = { method: string; path: string; tenant?: string; auth?: string };

async function serve(page: Page, answer: { status: number; json: unknown } = { status: 200, json: { id: 'op-7', email: 'joining@example.test', role: 'support' } }) {
  const asks: Ask[] = [];
  await page.route(/\/v1\//, async (r) => {
    const q = r.request();
    asks.push({ method: q.method(), path: new URL(q.url()).pathname, tenant: q.headers()['x-tenant'], auth: q.headers()['authorization'] });
    if (q.method() === 'POST') return r.fulfill({ status: answer.status, json: answer.json });
    await r.fulfill({ status: 403, json: { code: 'platform.not_operator', params: {}, status: 403 } });
  });
  return asks;
}
const card = (page: Page) => page.locator('[data-section="join"]');

test('the link opens the join page outside the console, asks nothing until Join, then joins once with the sign-in', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Join the platform team');
  // no menu and no platform list: the person is no operator yet, so the console's reads would all be refused
  await expect(page.locator('#console-nav')).toHaveCount(0);
  await expect(card(page)).toContainText('if this is the address the invitation names, join now');
  expect(asks).toEqual([]);
  // sent twice in one tick: one join
  await card(page).getByRole('button', { name: 'Join' }).evaluate((b: HTMLButtonElement) => (b.click(), b.click()));
  await expect(card(page).getByRole('status')).toHaveText('You joined as joining@example.test, Support.');
  expect(asks).toEqual([{ method: 'POST', path: '/v1/platform/operator-requests/r-live/join', tenant: undefined, auth: 'Bearer test-token' }]);
  // the link opens the console in the same page, with its menu
  await card(page).getByRole('link', { name: 'Open the platform console' }).click();
  await expect(page).toHaveURL(/#\/platform\/home$/);
  await expect(card(page)).toHaveCount(0);
  await expect(page.locator('#console-nav')).toHaveCount(1);
});

for (const [code, status, words] of [
  ['platform.no_invitation', 404, 'This invitation is not open for this address: it was taken back, it lapsed, or it names another address. Ask an administrator for a new one.'],
  ['platform.operator_exists', 409, 'This sign-in is already on the platform team.'],
  ['auth.invalid_token', 401, "This sign-in is an agency's, not the platform team's. Sign in as a platform operator, then open the link again."],
  ['redeem.limited', 429, 'Joining was refused (redeem.limited).'],
] as const)
  test(`a join refused with ${code} reads in words, and Join stays offered`, async ({ page }) => {
    await serve(page, { status, json: { code, params: {}, status } });
    await open(page, LIVE, at, 1280);
    await card(page).getByRole('button', { name: 'Join' }).click();
    await expect(card(page).getByRole('alert')).toHaveText(words);
    await expect(card(page).getByRole('button', { name: 'Join' })).toBeEnabled();
  });

test('an id in the link is sent as it was handed over, encoded once', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, '#/platform/join/a%2Fb', 1280);
  await card(page).getByRole('button', { name: 'Join' }).click();
  await expect(card(page).getByRole('status')).toBeVisible();
  expect(asks.map((a) => a.path)).toEqual(['/v1/platform/operator-requests/a%2Fb/join']);
});

test('signed out, the link shows the sign-in first', async ({ page }) => {
  await page.goto(`${LIVE}${at}`);
  await expect(page.getByRole('heading', { level: 1 })).not.toHaveText('Join the platform team');
  await expect(page.locator('[data-section="join"]')).toHaveCount(0);
});

test('the fixtures build shows the page and joins nobody', async ({ page }) => {
  const asks = await serve(page);
  await open(page, FIXTURES, at, 390);
  await expect(card(page).getByRole('note')).toHaveText('The fixtures build joins nobody: the button is off.');
  await expect(card(page).getByRole('button', { name: 'Join' })).toBeDisabled();
  expect(asks).toEqual([]);
});

test('French', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280, '?locale=fr');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Rejoindre l\'équipe de la plateforme');
  await card(page).getByRole('button', { name: 'Rejoindre' }).click();
  await expect(card(page).getByRole('status')).toHaveText('Vous avez rejoint l\'équipe : joining@example.test, Assistance.');
});
