// The tutor journey in the usager app (the Expo web export the server serves under /app/native/), at phone size,
// against the real kernel API: from the sign-in link to the role home, the Reports tab, the draft section of a past
// session; the tutor writes it (text, eight ratings, the activities), scores the pupil and hands it in. Data: the
// `agency-reports` tenant of crates/server/tests/seed/reports.json (as test/live/reports.spec.ts on the web renderer);
// the pages are the tutoring tenant's. It changes the seeded data: run it once per server start.
import { expect, test } from '@playwright/test';
import { APP, onScreen, seeded, signInLink, tabs, watch } from './util.ts';

const DATA = 'agency-reports';
test.describe.configure({ mode: 'serial' });

test('a tutor writes their section, scores the pupil and hands it in', async ({ page }) => {
  const errors = watch(page);
  const d = seeded(DATA);
  const section = d.ids['section_draft.0'];
  await page.goto(signInLink(d.tokens.tutor, 'tutor'));
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  await tabs(page).getByRole('link', { name: /Reports/ }).click();
  await expect(page).toHaveURL(`${APP}/page.reports`);
  const main = page.getByRole('main');
  await expect(main).toContainText('Draft');
  // the draft row's link opens the record's own path
  await page.getByTestId(`row-${section}`).getByRole('link').first().click();
  await expect(page).toHaveURL(`${APP}/page.report/${section}`);
  await expect(main).toContainText('Draft');
  await main.getByRole('button', { name: 'Write', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`${APP}/page.report/${section}\\?write=`));
  const write = page.getByRole('form', { name: 'Write the report' });
  await write.getByLabel('Subject').fill('Reading');
  await write.getByLabel('Summary').fill('Reading aloud, two chapters');
  await write.getByRole('radio', { name: 'On track' }).click();
  for (const [rating, n] of [['Overall', 4], ['Attention', 4], ['Engagement', 5], ['Participation', 4], ['Understanding', 3], ['Focus', 4], ['Motivation', 5], ['Autonomy', 3]] as const)
    await write.getByRole('radiogroup', { name: rating, exact: true }).getByRole('radio', { name: String(n), exact: true }).click();
  await write.getByRole('checkbox', { name: 'Reading', exact: true }).click();
  await write.getByRole('checkbox', { name: 'Discussion', exact: true }).click();
  const saved = page.waitForRequest((r) => r.method() === 'PATCH' && r.url().includes('/v1/records/report_section/') && !r.url().includes('dry_run'));
  await write.getByRole('button', { name: 'Save' }).click();
  const body = (await saved).postDataJSON();
  expect([body.subject, body.activities, body.rating_engagement]).toEqual(['Reading', ['reading', 'discussion'], 5]);
  // the form's on_success closes it: back to the record's path
  await expect(page).toHaveURL(`${APP}/page.report/${section}`);
  await expect(main).toContainText('Reading aloud, two chapters');
  // one score row per pupil
  await main.getByRole('tab', { name: 'Scores' }).click();
  await main.getByRole('button', { name: 'Score', exact: true }).first().click();
  const score = page.getByRole('form', { name: 'Score a pupil' });
  await score.getByRole('radio', { name: 'Secure' }).click();
  await score.getByRole('radio', { name: 'Engaged', exact: true }).click();
  await score.getByRole('button', { name: 'Save' }).click();
  await expect(page).toHaveURL(`${APP}/page.report/${section}`);
  await main.getByRole('tab', { name: 'Scores' }).click();
  await expect(main.getByRole('tabpanel')).toContainText('Secure');
  await main.getByRole('tab', { name: 'Details' }).click();
  // hand in, then confirm (the command's `confirm:`): the kernel takes the command, and the status shows it
  // ("Handed in" is also a field label: the status line is checked, not the page text)
  await main.getByRole('button', { name: 'Hand in' }).click();
  const handed = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().includes('hand_in') && !r.url().includes('dry_run'));
  await main.getByRole('button', { name: 'Hand in' }).last().click();
  expect((await handed).status()).toBe(200);
  await expect(main.getByRole('button', { name: 'Back' })).toHaveCount(0);
  await expect(main.getByText('Status', { exact: true }).locator('xpath=following-sibling::*[1]')).toHaveText('Handed in');
  await page.screenshot({ path: new URL('../../out/native-results/tutor-handed-in.png', import.meta.url).pathname });
  expect(errors).toEqual([]);
});
