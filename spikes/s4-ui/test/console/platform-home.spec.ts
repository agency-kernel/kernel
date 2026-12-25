// The platform team's home (row bo-platform-home, design PlatformHome) on GET /v1/platform/overview: counts only, no
// agency and no person (ADR 029). With agencies whose data did not answer, the support numbers say "at least".
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const HOME = '#/platform/home';
const main = (page: Page) => page.locator('main.content');
const card = (page: Page, id: string) => page.locator(`[data-card="${id}"]`);
const N = { tenants_active: 2, tenants_suspended: 1, support_live: 1, support_waiting: 1, operator_requests_waiting: 1, unreachable: 0 };
const live = async (page: Page, answer: object, status = 200) => {
  await page.route('**/v1/platform/overview', (r) => r.fulfill({ status, json: answer }));
  await open(page, LIVE, HOME, 1280);
};

test('what waits for the team, with where to answer it; the agencies counted; the newest changes', async ({ page }) => {
  await open(page, FIXTURES, HOME, 1280);
  await expect(main(page).locator('h2').first()).toHaveText('2 things wait for you');
  await expect(main(page).locator('.need')).toHaveText([
    'Support access waiting for a second person to agree: 1 Answer',
    'Team changes waiting for a second administrator: 1 Answer',
  ]);
  await expect(main(page).locator('.need a').first()).toHaveAttribute('href', '#/platform/support');
  await expect(card(page, 'agencies')).toContainText('2 open · 1 suspended');
  await expect(card(page, 'agencies')).toContainText('Support access open now: 1');
  await expect(main(page).getByRole('link', { name: 'Add an agency' })).toHaveAttribute('href', '#/platform/agencies');
  // the three newest rows of the platform's log, in UTC, and the way to all of it
  await expect(card(page, 'last-changes').locator('li')).toHaveCount(3);
  await expect(card(page, 'last-changes').locator('li').first()).toContainText('ops@example.test');
  await expect(card(page, 'last-changes').locator('li').first()).toContainText('Dec 20, 2026, 4:45 PM UTC');
  await expect(card(page, 'last-changes').getByRole('link', { name: 'See everything' })).toHaveAttribute('href', '#/platform/support');
  await expect(main(page)).not.toContainText('Not connected');
});

test('product build: nothing waiting reads so, and lists nothing to answer', async ({ page }) => {
  await live(page, { ...N, support_waiting: 0, operator_requests_waiting: 0 });
  await expect(main(page).locator('h2').first()).toHaveText('Nothing waits for you right now');
  await expect(main(page).locator('.need')).toHaveCount(0);
  await expect(main(page).locator('[data-state="unreachable"]')).toHaveCount(0);
});

test('product build: agencies not reachable: the support numbers say at least, never a count, and Try again reads again', async ({ page }) => {
  let asked = 0;
  await page.route('**/v1/platform/overview', (r) => ((asked += 1), r.fulfill({ json: { ...N, support_waiting: 2, operator_requests_waiting: 0, unreachable: 3 } })));
  await open(page, LIVE, HOME, 1280);
  await expect(main(page).locator('h2').first()).toHaveText('At least 2 things wait for you');
  await expect(main(page).locator('.need')).toHaveText(['Support access waiting for a second person to agree: at least 2 Answer']);
  await expect(card(page, 'agencies')).toContainText('Support access open now: at least 1');
  // the agencies themselves are counted whatever their data does
  await expect(card(page, 'agencies')).toContainText('2 open · 1 suspended');
  const note = main(page).locator('[data-state="unreachable"]');
  await expect(note).toContainText('3 agencies could not be counted just now');
  await note.getByRole('button', { name: 'Try again' }).click();
  await expect.poll(() => asked).toBe(2);
});

test('product build: with nothing counted and agencies away, it never says nothing waits', async ({ page }) => {
  await live(page, { ...N, support_waiting: 0, operator_requests_waiting: 0, unreachable: 1 });
  await expect(main(page).locator('h2').first()).toHaveText('Nothing that could be counted waits for you');
  await expect(main(page).locator('[data-state="unreachable"]')).toContainText('1 agency could not be counted just now: its support access');
});

test('product build: a refusal reads in words; the log still shows', async ({ page }) => {
  await page.route('**/v1/platform/audit*', (r) => r.fulfill({ json: { items: [], next: null } }));
  await live(page, { code: 'platform.not_allowed', params: {}, status: 403 }, 403);
  await expect(main(page).getByRole('alert').first()).toHaveText("Your role can't see this.");
  await expect(main(page)).not.toContainText(/\d+ open/);
  await expect(card(page, 'last-changes').locator('p')).toHaveText('No change yet.');
});

test('in French', async ({ page }) => {
  await open(page, FIXTURES, HOME, 390, '?locale=fr');
  await expect(main(page).locator('h2').first()).toHaveText('2 choses vous attendent');
  await expect(card(page, 'agencies')).toContainText('2 ouvertes · 1 suspendues');
});

test.describe('in a browser away from UTC', () => {
  test.use({ timezoneId: 'America/New_York' });
  test('product build: only the three newest changes, each at its time in UTC', async ({ page }) => {
    const row = (i: number) => ({ id: `r${i}`, at: `2026-12-2${i}T09:30:00Z`, tenant: null, actor: 'u', actor_email: `ops${i}@example.test`, action: 'tenant.create', entity: 'tenant', entity_id: 'x', detail: {} });
    await page.route('**/v1/platform/audit*', (r) => r.fulfill({ json: { items: [4, 3, 2, 1].map(row), next: null } }));
    await live(page, N);
    await expect(card(page, 'last-changes').locator('li')).toHaveCount(3);
    await expect(card(page, 'last-changes').locator('li').first()).toContainText('ops4@example.test');
    await expect(card(page, 'last-changes').locator('li').first()).toContainText('Dec 24, 2026, 9:30 AM UTC');
    await expect(card(page, 'last-changes')).not.toContainText('ops1@example.test');
  });
});
