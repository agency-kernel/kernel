// The drop-ins block (f-permanences) on the tutoring agency's records API: the sessions under way and the next one,
// as `GET /v1/drop-ins` serves them; none: a plain sentence; a refusal: its reason, never an empty list.
import { expect, test, type Page } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const TUTOR = { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.drop_ins' };
const block = (page: Page) => page.locator('[data-node="drop_ins"]');
const at = (h: number) => `2027-01-02T${String(h).padStart(2, '0')}:00:00Z`;
const session = (id: string, title: string, from: number, places: number | null) => ({ id, title, audience: 'tutors', starts_at: at(from), ends_at: at(from + 1), time_zone: 'UTC', places });

async function serve(page: Page, dropIns: { status?: number; json: unknown }) {
  await page.route('**/v1/**', (route) => {
    if (new URL(route.request().url()).pathname.endsWith('/v1/drop-ins')) return route.fulfill({ status: dropIns.status ?? 200, json: dropIns.json });
    return route.fulfill({ json: { items: [], rows: [], more: false } });
  });
}

test('(drop-ins) under way and next, with their places; texts in the reader\'s language', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 900 });
  await serve(page, { json: { current: [session('d1', 'Homework help', 9, 6), session('d2', 'Open door', 9, null)], next: session('d3', 'Exam questions', 14, 1) } });
  noErrors(await open(page, url(WEB, TUTOR, 'web-1'), false));
  await expect(block(page).getByRole('heading', { name: 'Drop-in sessions' })).toBeVisible();
  const now = block(page).getByRole('list', { name: 'Under way' });
  await expect(now.getByRole('listitem')).toHaveCount(2);
  await expect(now.getByRole('listitem').nth(0)).toContainText('Homework help');
  await expect(now.getByRole('listitem').nth(0)).toContainText('6 places');
  await expect(now.getByRole('listitem').nth(1).locator('.drop-ins-places'), 'no cap: no places shown').toHaveCount(0);
  const next = block(page).getByRole('list', { name: 'Next' });
  await expect(next.getByRole('listitem')).toHaveCount(1);
  await expect(next).toContainText('Exam questions');
  await expect(next).toContainText('1 place');
  await page.unrouteAll({ behavior: 'ignoreErrors' });

  await serve(page, { json: { current: [session('d1', 'Homework help', 9, 6)], next: null } });
  noErrors(await open(page, url(WEB, TUTOR, 'web-1', 'fr'), false));
  await expect(block(page).getByRole('heading', { name: 'Permanences' })).toBeVisible();
  await expect(block(page).getByRole('list', { name: 'En cours' })).toContainText('6 places');
  await expect(block(page).getByRole('list', { name: 'Prochaine' })).toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('(drop-ins) none offered: a sentence, no lists', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await serve(page, { json: { current: [], next: null } });
  noErrors(await open(page, url(WEB, TUTOR, 'web-1'), false));
  await expect(block(page)).toContainText('No drop-in session for you at the moment.');
  await expect(block(page).getByRole('list')).toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test('(drop-ins) a refusal from the server shows its reason, never an empty list', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await serve(page, { status: 403, json: { type: 'about:blank', title: 'Forbidden', status: 403, code: 'access.denied', params: {} } });
  await open(page, url(WEB, TUTOR, 'web-1'), false);
  await expect(block(page).getByRole('alert')).toBeVisible();
  await expect(block(page)).not.toContainText('No drop-in session');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});

test.describe('a reader in New York', () => {
  test.use({ timezoneId: 'America/New_York' });
  test('(drop-ins) a session shows the agency\'s time, then the reader\'s own', async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    // 23:30Z: 00:30 the next day in Paris, 18:30 in New York
    await serve(page, { json: { current: [], next: { ...session('d1', 'Late help', 22, 3), starts_at: '2027-01-12T23:30:00Z', time_zone: 'Europe/Paris' } } });
    noErrors(await open(page, url(WEB, TUTOR, 'web-1'), false));
    await expect(block(page).getByRole('list', { name: 'Next' }), 'THE AGENCY\'S TIME, THEN THE READER\'S').toContainText(/12:30.*AM \(.*06:30.*PM your time\)/);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
});
