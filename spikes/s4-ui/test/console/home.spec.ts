// The agency's home (bo-ux-home, adopted design AgencyHome): what would you like to change (the common tasks and the
// settings' own words), what to look at (GET /v1/messages/failed) and the last change (GET /v1/audit). Setup steps
// have no endpoint, so the page shows none.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const HOME = `#/agency/${T1}/home`;
const find = (page: Page) => page.locator('.home-find');
const search = (page: Page) => page.getByRole('searchbox', { name: 'What would you like to change?' });
const card = (page: Page, id: string) => page.locator(`[data-card="${id}"]`);
const fixture = (name: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${name}.json`, import.meta.url), 'utf8'));
const FAILED = fixture('messages-failed');

test('the common tasks link to their pages; a search finds tasks and settings by their everyday words', async ({ page }) => {
  await open(page, FIXTURES, HOME, 1280);
  await expect(find(page).locator('a.task strong')).toHaveText(['Change reminders', 'Late alert', 'Add your logo and colours', 'Rename words', 'Invite someone', 'Why can’t someone see this?']);
  await search(page).fill('logo');
  await expect(find(page).locator('a.task')).toHaveCount(1);
  await expect(find(page).getByRole('link', { name: /Add your logo/ })).toHaveAttribute('href', `#/agency/${T1}/theme`);
  // "no show" is only one of the late alert setting's other words: the setting, by its sentence, links to How we work
  await search(page).fill('no show');
  const hit = find(page).locator('a.task[data-key="occurrence.late_alert_minutes"]');
  await expect(hit.locator('strong')).toHaveText('A provider who has not joined … minutes after the start is reported late.');
  await expect(hit).toHaveAttribute('href', `#/agency/${T1}/settings`);
  await expect(hit).toContainText('In How we work');
  // every word must match, in a task or a setting
  await search(page).fill('logo late');
  await expect(find(page).locator('a.task')).toHaveCount(0);
  await expect(find(page)).toContainText('Nothing matches. Try another word.');
  // no setup steps: there is no endpoint for them
  await expect(page.locator('main')).not.toContainText(/setup|of \d+ done/i);
});

test('to look at: how many messages were not sent; a cut list says more than, never none', async ({ page }) => {
  await open(page, FIXTURES, HOME, 1280);
  await expect(card(page, 'look-at')).toContainText('2 messages were not sent.');
  for (const [answer, words] of [
    [{ items: FAILED.items.slice(0, 1), more: false }, '1 message was not sent.'],
    [{ items: FAILED.items, more: true }, 'More than 2 messages were not sent.'],
    [{ items: [], more: true }, 'More than 0 messages were not sent.'],
    [{ items: [], more: false }, 'No message you can see failed to send.'],
  ] as const) {
    await page.unrouteAll();
  await page.goto('about:blank');
    await page.goto('about:blank');
    await page.route('**/v1/messages/failed', (r) => r.fulfill({ json: answer }));
    await open(page, LIVE, HOME, 1280);
    await expect(card(page, 'look-at').locator('p')).toHaveText(words);
  }
});

test('the last change: the newest row of the agency\'s own log, by whom and when in UTC, and the way to all changes', async ({ page }) => {
  await open(page, FIXTURES, HOME, 1280);
  // the fixture holds every agency's rows: this agency's newest only
  await expect(card(page, 'last-change').locator('p')).toHaveText('Changed a setting: Someone of the agency (00000000-0000-4000-8000-0000000c0007), Dec 19, 2026, 10:12 AM UTC.');
  await expect(card(page, 'last-change').getByRole('link', { name: 'See all changes or go back' })).toHaveAttribute('href', `#/agency/${T1}/publish`);
});

test('product build: both are read for the agency with its token, and an empty log or a refusal says so', async ({ page }) => {
  const asked: Record<string, string | undefined> = {};
  const row = { ...fixture('platform-audit').items[1], actor_email: 'admin@example.test', action: 'screens.publish', at: '2026-12-24T09:30:00Z' };
  await page.route('**/v1/audit', (r) => ((asked.audit = r.request().headers()['x-tenant']), r.fulfill({ json: { items: [row], next: null } })));
  await page.route('**/v1/messages/failed', (r) => ((asked.failed = r.request().headers()['x-tenant']), r.fulfill({ status: 403, json: { code: 'access.denied' } })));
  await open(page, LIVE, HOME, 1280);
  await expect(card(page, 'last-change').locator('p')).toHaveText('Published its screens: admin@example.test, Dec 24, 2026, 9:30 AM UTC.');
  await expect(card(page, 'look-at').getByRole('alert')).toHaveText("Your role can't see this.");
  expect(asked).toEqual({ audit: T1, failed: T1 });
  await page.unrouteAll();
  await page.goto('about:blank');
  await page.route('**/v1/audit', (r) => r.fulfill({ json: { items: [], next: null } }));
  await open(page, LIVE, HOME, 1280);
  await expect(card(page, 'last-change').locator('p')).toHaveText('No change yet.');
});

test("product build: a setting of the platform's level is never offered to the agency", async ({ page }) => {
  const explain = fixture('settings-explain');
  const platform = { ...explain.items[0], key: 'workers.scan_batch', label: 'Scan batch', level: 'platform', sentence: 'Scan {value} rows.', words: ['scan'] };
  await page.route('**/v1/settings/explain**', (r) => r.fulfill({ json: { ...explain, items: [...explain.items, platform] } }));
  await open(page, LIVE, HOME, 1280);
  await search(page).fill('scan');
  await expect(find(page).locator('a.task')).toHaveCount(0);
});

test('in French', async ({ page }) => {
  await open(page, FIXTURES, HOME, 390, '?locale=fr');
  await expect(page.getByRole('searchbox', { name: 'Que voulez-vous changer ?' })).toBeVisible();
  await expect(card(page, 'look-at')).toContainText("2 messages n'ont pas été envoyés.");
  await expect(card(page, 'last-change').locator('h2')).toHaveText('Dernière modification');
});
