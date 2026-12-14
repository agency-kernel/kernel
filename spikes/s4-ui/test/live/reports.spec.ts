// Session reports (planning step 13, screens of agency-kernel/platform#94) against the real kernel API: a tutor
// writes, scores and hands in their section; a coordinator returns it, validates it and reopens it for a correction.
// Data: the `agency-reports` tenant of crates/server/tests/seed/reports.json (two delivered sessions, their sections
// opened through real commands: one a draft, one validated). Its tokens are read here; the pages are the tutoring
// back office's (`tenant=` picks the screen config, the token picks the data).
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const DATA = 'agency-reports';
const UI = 'oakridge-tutoring';
const seeded = (): Seeded[string] => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[DATA];

test.use({ timezoneId: 'UTC' });
test.describe.configure({ mode: 'serial' });

/** Opens `page` (a route with its params) as member `who` under UI role `role`; confirms are accepted. */
const confirming = new WeakSet<Page>();
async function open(page: Page, who: string, role: string, route: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  if (!confirming.has(page)) {
    confirming.add(page);
    // a confirmed action asks in the app's own dialog (G-UX-2): say yes each time it opens
    await page.addLocatorHandler(page.getByRole('alertdialog'), (d) => d.locator('[data-confirm="yes"]').click());
  }
  await signIn(page, seeded().tokens[who]);
  await page.goto(`/?tenant=${UI}&roles=${role}&client=web-1&locale=en#/${route}`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}
const section = () => seeded().ids['section_draft.0'];
const detail = (page: Page) => page.locator('[data-node="detail"]');
const shot = (page: Page, name: string) => page.screenshot({ path: new URL(`../shots/reports-live-${name}.png`, import.meta.url).pathname, fullPage: true });

test('a tutor writes their section, scores the pupil and hands it in', async ({ page }) => {
  const errors = await open(page, 'tutor', 'tutor', `page.report?id=${section()}`);
  await expect(detail(page)).toContainText('Draft');
  await detail(page).getByRole('button', { name: 'Write' }).click();
  const write = page.getByRole('dialog', { name: 'Write the report' });
  await write.getByLabel('Progress').selectOption({ label: 'On track' });
  await expect(write.locator('form')).toHaveAttribute('data-preview', 'ok');
  await write.getByLabel('Summary').fill('Reading aloud, two chapters');
  await expect(write.locator('form')).toHaveAttribute('data-preview', 'ok');
  await expect(write.getByLabel('Summary')).toHaveValue('Reading aloud, two chapters');
  await expect(write.getByLabel('Progress')).toHaveValue('on_track');
  // The rest of what hand-in requires (G14): the subject, eight ratings on a 1–5 scale, and the activities done,
  // several of them, sent as a list.
  await write.getByLabel('Subject').fill('Reading');
  for (const [rating, n] of [['Overall', 4], ['Attention', 4], ['Engagement', 5], ['Participation', 4], ['Understanding', 3], ['Focus', 4], ['Motivation', 5], ['Autonomy', 3]] as const) {
    await write.getByRole('group', { name: rating, exact: true }).getByLabel(String(n), { exact: true }).check();
  }
  const activities = write.getByRole('group', { name: 'Activities', exact: true });
  await activities.getByLabel('Reading', { exact: true }).check();
  await activities.getByLabel('Discussion', { exact: true }).check();
  await expect(write.locator('form')).toHaveAttribute('data-preview', 'ok');
  const saved = page.waitForRequest((r) => r.method() === 'PATCH' && r.url().includes('/v1/records/report_section/') && !r.url().includes('dry_run'));
  await write.getByRole('button', { name: 'Save' }).click();
  const body = (await saved).postDataJSON();
  expect([body.activities, body.rating_engagement, body.subject]).toEqual([['reading', 'discussion'], 5, 'Reading']);
  await expect(detail(page)).toContainText('Reading aloud, two chapters');
  // One score row per pupil, scored from its own dialog.
  await page.getByRole('tab', { name: 'Scores' }).click();
  await page.locator('[data-node="score_list"]').getByRole('button', { name: 'Score' }).first().click();
  const score = page.getByRole('dialog', { name: 'Score a pupil' });
  await score.getByLabel('Score', { exact: true }).selectOption({ label: 'Secure' });
  await expect(score.locator('form')).toHaveAttribute('data-preview', 'ok');
  await score.getByLabel('Attitude', { exact: true }).selectOption({ label: 'Engaged' });
  await expect(score.locator('form')).toHaveAttribute('data-preview', 'ok');
  await expect(score.getByLabel('Score', { exact: true })).toHaveValue('secure');
  await score.getByRole('button', { name: 'Save' }).click();
  await expect(page.locator('[data-node="score_list"]')).toContainText('Secure');
  await page.getByRole('tab', { name: 'Details' }).click();
  await detail(page).getByRole('button', { name: 'Hand in' }).click();
  await expect(detail(page)).toContainText('Handed in');
  await shot(page, 'tutor-handed-in');
  expect(errors).toEqual([]);
});

test('a coordinator returns it to its author with a reason; the tutor sees it as a draft again', async ({ page }) => {
  let errors = await open(page, 'coordinator', 'coordinator', `page.report?id=${section()}`);
  await expect(detail(page)).toContainText('Handed in');
  await detail(page).getByRole('button', { name: 'Return' }).click();
  const back = page.getByRole('dialog', { name: 'Return to the author' });
  await back.getByLabel('Reason *').selectOption({ label: 'Incomplete' });
  await expect(back.locator('form')).toHaveAttribute('data-preview', 'ok');
  await back.getByRole('button', { name: 'Save' }).click();
  await expect(detail(page)).toContainText('Draft');
  await expect(detail(page)).toContainText('Incomplete');
  expect(errors).toEqual([]);
  errors = await open(page, 'tutor', 'tutor', `page.report?id=${section()}`);
  await expect(detail(page)).toContainText('Draft');
  await detail(page).getByRole('button', { name: 'Hand in' }).click();
  await expect(detail(page)).toContainText('Handed in');
  expect(errors).toEqual([]);
});

test('a coordinator validates it, then reopens it for a correction', async ({ page }) => {
  const errors = await open(page, 'coordinator', 'coordinator', `page.report?id=${section()}`);
  await detail(page).getByRole('button', { name: 'Validate' }).click();
  await expect(detail(page)).toContainText('Validated');
  await shot(page, 'coordinator-validated');
  await detail(page).getByRole('button', { name: 'Reopen' }).click();
  const reopen = page.getByRole('dialog', { name: 'Reopen for a correction' });
  await reopen.getByLabel('What to correct *').fill('The second chapter is missing');
  await expect(reopen.locator('form')).toHaveAttribute('data-preview', 'ok');
  await reopen.getByRole('button', { name: 'Save' }).click();
  await expect(detail(page)).toContainText('Draft');
  await expect(detail(page)).toContainText('Correction after validation');
  // The trail keeps each step with who acted.
  await page.getByRole('tab', { name: 'History' }).click();
  for (const action of ['hand_in', 'send_back', 'approve', 'reopen']) {
    await expect(page.locator(`[data-node="trail"] [data-action="${action}"]`).first()).toBeVisible();
  }
  expect(errors).toEqual([]);
});

test('a family reads their child\'s validated section without its internal fields, and nothing else', async ({ request }) => {
  const s = seeded();
  const get = (id: string, who: string) =>
    request.get(`/v1/records/report_section/${id}`, { headers: { authorization: `Bearer ${s.tokens[who]}` } });
  // Positive first: staff read the validated section.
  const staff = await get(s.ids['section_done.0'], 'coordinator');
  expect(staff.status()).toBe(200);
  expect((await staff.json()).status).toBe('validated');
  expect((await staff.json()).author_id).toBe(s.ids.tutor);
  const mine = await get(s.ids['section_done.0'], 'parent');
  expect(mine.status()).toBe(200);
  const body = await mine.json();
  // a family reads only the messages for them: the assessment and the internal review stay behind field masks
  expect([body.message_to_parent, body.summary, body.author_id, body.returned_reason, body.returned_at]).toEqual(['A good start to the term', null, null, null, null]);
  const missing = await (await get('00000000-0000-7000-8000-000000000000', 'parent')).json();
  for (const [key, who] of [['section_done.0', 'parent2'], ['section_draft.0', 'parent2'], ['section_draft.0', 'parent']]) {
    const r = await get(s.ids[key], who);
    expect([r.status(), await r.json()], `${who} on ${key}`).toEqual([404, missing]);
  }
});
