// Planning (step 14, timed cut): the sessions list, filters, detail with its history tab, and the cancel and move
// dialogs, rendered from config by the web renderer against the real kernel API (§6.3 E3, E4a; scope probes).
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const T = 'oakridge-tutoring';
const seeded = (): Seeded[string] => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[T];

// Instants are shown and entered in the reader's zone: fixed here so the expectations are exact.
test.use({ timezoneId: 'UTC' });

/** Opens the sessions page as member `who` (token) under UI role `role`. */
async function open(page: Page, who: string, role: string, args = '') {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  // another reader on the same URL: a fresh load, so the page signs in again (a hash change would not reload)
  await page.goto('about:blank');
  await signIn(page, seeded().tokens[who]);
  await page.goto(`/?tenant=${T}&roles=${role}&client=web-1&locale=en#/page.sessions${args ? `?${args}` : ''}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}
const shot = (page: Page, name: string) => page.screenshot({ path: new URL(`../shots/planning-${name}.png`, import.meta.url).pathname, fullPage: true });
const total = (page: Page) => page.locator('[data-node="list"] [data-total]');
const row = (page: Page, key: string) => page.locator(`[data-node="list"] [data-row="${seeded().ids[key]}"]`);

test.describe.configure({ mode: 'serial' });

test('scope: a coordinator lists the sessions of their sites only; another site\'s history is not found', async ({ page, request }) => {
  const s = seeded();
  let errors = await open(page, 'coordinator', 'coordinator');
  await expect(total(page)).toHaveAttribute('data-total', '9');
  await expect(row(page, 's_s1')).toHaveCount(0);
  const auth = { authorization: `Bearer ${s.tokens.coordinator}` };
  const hidden = await request.get(`/v1/history/occurrence/${s.ids.s_s1}`, { headers: auth });
  const missing = await request.get('/v1/history/occurrence/00000000-0000-7000-8000-000000000000', { headers: auth });
  expect([hidden.status(), await hidden.json()]).toEqual([404, await missing.json()]);
  // The same id through the UI: the drawer shows nothing of it.
  await page.goto(page.url().replace(/#.*/, `#/page.sessions?id=${s.ids.s_s1}`));
  await expect(page.locator('[data-node="detail"]')).toHaveCount(0);
  await expect(page.locator('[data-node="trail"] li')).toHaveCount(0);
  expect(errors).toEqual([]);
  errors = await open(page, 'planner', 'coordinator');
  await expect(total(page)).toHaveAttribute('data-total', '11');
  await page.setViewportSize({ width: 1400, height: 900 });
  await shot(page, 'list-desktop');
  await page.setViewportSize({ width: 390, height: 844 });
  await shot(page, 'list-compact');
  await page.setViewportSize({ width: 1280, height: 720 });
  // A tutor lists only the sessions they deliver.
  await open(page, 'tutor', 'tutor');
  await expect(total(page)).toHaveAttribute('data-total', '8');
  await expect(row(page, 's_n4')).toHaveCount(0);
});

test('E3: cancel with reason "other" needs a detail; then the row is cancelled and its actions say why not', async ({ page }) => {
  const errors = await open(page, 'planner', 'coordinator');
  await row(page, 's_n5').getByRole('button', { name: 'Cancel the session' }).click();
  const dialog = page.getByRole('dialog', { name: 'Cancel the session' });
  const form = dialog.locator('form');
  await dialog.getByLabel('Reason *').selectOption({ label: 'Other' });
  // The server's preview already refuses it (detail missing); an untouched field's refusal shows on the save, at
  // that field, with the pack's text, and nothing is written.
  await expect(form).toHaveAttribute('data-preview', 'refused');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByRole('alert')).toContainText('Details is required');
  await expect(dialog.getByLabel('Details')).toHaveAttribute('aria-invalid', 'true');
  await shot(page, 'cancel-dialog');
  await dialog.getByLabel('Details').fill('Room flooded');
  await expect(form).toHaveAttribute('data-preview', 'ok');
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Save' }).click();
  const drawer = page.getByRole('dialog', { name: 'Session' });
  await expect(drawer.locator('[data-node="detail"]')).toContainText('Cancelled');
  await drawer.getByRole('link', { name: 'Close' }).click();
  const r = row(page, 's_n5');
  await expect(r).toContainText('Cancelled');
  for (const name of ['Cancel the session', 'Move the session']) {
    const b = r.getByRole('button', { name });
    await expect(b).toHaveAttribute('aria-disabled', 'true');
    await expect(b).toHaveAccessibleDescription('Not possible while Cancelled');
  }
  // Filter by state: the cancelled session alone.
  const bar = page.locator('[data-node="filters"]');
  const term = bar.locator('[data-group] > [data-field="status"]').first();
  await term.locator('select').first().selectOption('in');
  await term.locator('input[type="checkbox"][value="cancelled"]').check();
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect(total(page)).toHaveAttribute('data-total', '1');
  await expect(row(page, 's_n5')).toHaveCount(1);
  expect(errors).toEqual([]);
});

test('E4a: a tutor moves their session from its detail; the history tab shows the move with its reason', async ({ page }) => {
  const s = seeded();
  const errors = await open(page, 'tutor', 'tutor', `id=${s.ids.s_n2}`);
  const drawer = page.getByRole('dialog', { name: 'Session' });
  await expect(drawer.locator('[data-node="detail"]')).toContainText('Planned');
  await drawer.getByRole('button', { name: 'Move the session' }).click();
  const dialog = page.getByRole('dialog', { name: 'Move the session' });
  // The current slot is the starting point; the same slot is refused by the server's preview.
  await expect(dialog.getByLabel('New start *')).toHaveValue('2027-01-18T16:00');
  await dialog.getByLabel('Reason *').selectOption({ label: 'A change of schedule' });
  await expect(dialog.getByRole('alert')).toBeVisible();
  await dialog.getByLabel('New start *').fill('2027-01-19T17:30');
  await dialog.getByLabel('New end *').fill('2027-01-19T18:30');
  await expect(dialog.locator('form')).toHaveAttribute('data-preview', 'ok');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(drawer.locator('[data-node="detail"]')).toContainText('Jan 19, 2027');
  await drawer.getByRole('tab', { name: 'History' }).click();
  const move = drawer.locator('[data-node="trail"] [data-action="move"]');
  await expect(move).toHaveCount(1);
  await expect(move).toContainText('Move the session');
  await expect(move.locator('[data-actor]')).toHaveText('You');
  await expect(move.locator('[data-input="reason"]')).toContainText('A change of schedule');
  await expect(move.locator('[data-input="starts_at"]')).toContainText('Jan 19, 2027');
  await expect(move.locator('[data-input="starts_at"]')).toContainText('05:30 PM');
  // Newest first: the move above the creation.
  await expect(drawer.locator('[data-node="trail"] li').last()).toHaveAttribute('data-action', 'create');
  await shot(page, 'detail-history');
  expect(errors).toEqual([]);
});

test('E3 in the history: the cancel shows its state change, reason and detail to another reader', async ({ page }) => {
  const s = seeded();
  await open(page, 'coordinator', 'coordinator', `id=${s.ids.s_n5}`);
  const drawer = page.getByRole('dialog', { name: 'Session' });
  await drawer.getByRole('tab', { name: 'History' }).click();
  const cancel = drawer.locator('[data-node="trail"] [data-action="cancel"]');
  await expect(cancel.locator('.history-state')).toHaveText('Planned → Cancelled');
  await expect(cancel.locator('[data-input="reason"]')).toContainText('Other');
  await expect(cancel.locator('[data-input="detail"]')).toContainText('Room flooded');
  await expect(cancel.locator('[data-actor]')).toHaveText('A staff member');
  await shot(page, 'history-cancel-other-reader');
});

test('a change made meanwhile is refused, not overwritten: the dialog sends the version it was opened on', async ({ page, request }) => {
  const s = seeded();
  const errors = await open(page, 'planner', 'coordinator', `cancel=${s.ids.s_n4}`);
  const dialog = page.getByRole('dialog', { name: 'Cancel the session' });
  await dialog.getByLabel('Reason *').selectOption({ label: 'The site is closed' });
  await expect(dialog.locator('form')).toHaveAttribute('data-preview', 'ok');
  // Someone else moves the session while the dialog is open.
  const auth = { authorization: `Bearer ${s.tokens.planner}` };
  const moved = await request.post(`/v1/records/occurrence/${s.ids.s_n4}/move`, {
    headers: auth,
    data: { inputs: { starts_at: '2027-02-01T16:00:00Z', ends_at: '2027-02-01T17:00:00Z', reason: 'schedule_change' } },
  });
  expect(moved.status()).toBe(200);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByRole('alert')).toContainText('Someone else changed this record');
  const now = await (await request.get(`/v1/records/occurrence/${s.ids.s_n4}`, { headers: auth })).json();
  expect(now.status).toBe('planned');
  expect(errors).toEqual([]);
});
