// Every agency's connected services for the platform team (GET /v1/platform/connections, ADR 029 and 037): the state
// of each and its coded last failure, with the operator's token and no X-Tenant. An agency whose data did not answer
// reads "not reachable right now" with Try again, never "down", "failed" or "none chosen". The product build against
// a mocked endpoint, then the fixtures build.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const at = '#/platform/connections';
const answer = JSON.parse(readFileSync(new URL('../../console/fixtures/platform-connections.json', import.meta.url), 'utf8'));
const card = (page: Page) => page.locator('[data-section="health"]');
const agency = (page: Page, n: number) => card(page).locator(`tr[data-agency="00000000-0000-4000-8000-00000000a00${n}"]`);

async function serve(page: Page, json: unknown = answer) {
  const asks: (string | undefined)[] = [];
  await page.route('**/v1/platform/connections', (r) => (asks.push(r.request().headers()['x-tenant']), r.fulfill({ json })));
  return asks;
}

test('each agency with each service: its state, when it changed in UTC, and the failure code under Details', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  // a tab of Agencies
  await expect(page.getByRole('navigation', { name: 'Agencies' }).getByRole('link', { name: 'Connections' })).toHaveAttribute('aria-current', 'page');
  await expect(page.getByTestId('health-summary')).toContainText('3 agencies · 1 with a failing service · 1 not reachable right now');
  await expect(agency(page, 1)).toHaveCount(2);
  await expect(agency(page, 1).first().locator('th')).toContainText('Example Tutoring North');
  const sms = card(page).locator('tr[data-kind="sms"]');
  await expect(sms.locator('td').nth(0)).toHaveText('sms');
  await expect(sms.locator('td').nth(1)).toHaveText('example_sms');
  await expect(sms.locator('.chip')).toHaveText('Failing');
  await expect(sms).toContainText('Dec 24, 2026, 6:40 PM UTC');
  await expect(sms.locator('details.support')).toContainText('connection.refused');
  await expect(card(page).locator('tr[data-kind="email"] .chip')).toHaveText('On');
  // a suspended agency with none chosen says so, which is not the same as not reachable
  await expect(agency(page, 3)).toContainText('No service chosen yet');
  await expect(agency(page, 3).locator('th')).toContainText('suspended');
  expect(asks.length).toBeGreaterThan(0);
  expect(asks.every((x) => x === undefined)).toBe(true);
});

test('an agency not reachable right now says so, never down or none chosen; Try again reads the list again', async ({ page }) => {
  const asks = await serve(page);
  await open(page, LIVE, at, 1280);
  await expect(agency(page, 2)).toHaveAttribute('data-reachable', 'false');
  await expect(agency(page, 2).locator('td')).toHaveText('Not reachable right now: its services are not known. Try again in a moment.');
  await expect(card(page)).not.toContainText(/\b(down|failed)\b/i);
  await expect(agency(page, 2)).not.toContainText('No service chosen');
  const before = asks.length;
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect.poll(() => asks.length).toBe(before + 1);
});

test('all reachable: no Try again', async ({ page }) => {
  await serve(page, { items: answer.items.filter((a: { reachable: boolean }) => a.reachable) });
  await open(page, LIVE, at, 1280);
  await expect(page.getByTestId('health-summary')).toContainText('2 agencies · 1 with a failing service · 0 not reachable right now');
  await expect(page.getByRole('button', { name: 'Try again' })).toHaveCount(0);
});

test('a state the console has no word for shows as sent', async ({ page }) => {
  await serve(page, { items: [{ ...answer.items[0], connections: [{ ...answer.items[0].connections[0], state: 'paused' }] }] });
  await open(page, LIVE, at, 1280);
  await expect(card(page).locator('.chip')).toHaveText('paused');
});

test('the fixtures build reads its fixture, no server; French', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await open(page, FIXTURES, at, 390, '?locale=fr');
  await expect(page.getByTestId('health-summary')).toContainText('3 agences · 1 avec un service en échec · 1 pas joignables pour l\'instant');
  await expect(agency(page, 2).locator('td')).toHaveText('Pas joignable pour l\'instant : ses services ne sont pas connus. Réessayez dans un moment.');
  expect(asked).toEqual([]);
});
