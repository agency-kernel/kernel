import { expect, test } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const FIGURES = `#/agency/${T1}/figures`;
const draft = async (page: import('@playwright/test').Page) =>
  JSON.parse((await page.evaluate((t) => sessionStorage.getItem(`console.draft.${t}`), T1)) ?? '{}');

test('each figure shows its goal and whose it is; a goal typed goes in the draft as the agency\'s goals', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const sessions = page.locator('[data-figure="sessions"]');
  const hours = page.locator('[data-figure="hours_done"]');
  const late = page.locator('[data-figure="late_reports"]');
  await expect(sessions.locator('[data-source]')).toHaveText("The app's goal");
  await expect(hours.locator('[data-source]')).toHaveText('Your goal');
  // the agency's own figure: its goal is in the figure itself, shown, never edited here
  await expect(late.locator('[data-source]'), 'FIGURES: AN OWN FIGURE\'S GOAL IS ITS OWN, NOT THE APP\'S').toHaveText('Goal: 3 or less');
  await expect(late.getByRole('textbox')).toHaveCount(0);
  await expect(late).toContainText('Your own figure');
  await expect(sessions.getByLabel('Goal')).toHaveValue('40');
  await expect(sessions.getByLabel('Still acceptable up to')).toHaveValue('30');
  // the agency sets its own goal for a pack figure: the whole map goes in the draft, its live goal kept
  await sessions.getByLabel('Goal').fill('45');
  await expect(sessions.locator('[data-source]')).toHaveText('Your goal');
  await expect(sessions).toContainText('Not live yet');
  // attendance_rate is a goal of a figure the list leaves out (a module that is off): it is kept, never dropped
  const goals = (await draft(page))['metrics.goals'];
  expect(goals.hours_done, 'FIGURES: A GOAL TYPED IS THE AGENCY\'S, BESIDE ITS LIVE ONES').toEqual({ better: 'more', value: 120 });
  expect(goals.attendance_rate, 'FIGURES: A GOAL OF A FIGURE NOT LISTED IS KEPT').toEqual({ value: 90, warn: 80, better: 'more' });
  expect(goals).toEqual({
    attendance_rate: { value: 90, warn: 80, better: 'more' },
    hours_done: { better: 'more', value: 120 },
    sessions: { value: 45, warn: 30, better: 'more' },
  });
  // lower is better: a higher-is-better goal turned round
  await hours.getByLabel('Better when').selectOption('less');
  expect((await draft(page))['metrics.goals'].hours_done).toEqual({ value: 120, warn: null, better: 'less' });
  await hours.getByLabel('Better when').selectOption('more');
  // back to the app's goal: what is left is the live map again, so nothing is in the draft
  await sessions.getByRole('button', { name: "Back to the app's goal" }).click();
  await expect(sessions.locator('[data-source]')).toHaveText("The app's goal");
  await expect(sessions.getByLabel('Goal')).toHaveValue('40');
  expect(await draft(page), 'FIGURES: THE LIVE GOALS AGAIN LEAVE NOTHING IN THE DRAFT').toEqual({});
});

test('a goal that is not a number stays out of the draft and says so', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const hours = page.locator('[data-figure="hours_done"]');
  await hours.getByLabel('Goal').fill('lots');
  await expect(hours.getByRole('alert'), 'FIGURES: A GOAL THAT IS NOT A NUMBER IS SAID SO').toHaveText('Type a number: this goal is not kept until it is one.');
  expect(await draft(page), 'FIGURES: NO GOAL THAT IS NOT A NUMBER IN THE DRAFT').toEqual({});
  await hours.getByLabel('Goal').fill('150');
  await expect(hours.getByRole('alert')).toHaveCount(0);
  expect((await draft(page))['metrics.goals'].hours_done.value).toBe(150);
});

test('typed key by key: a box left empty puts the live goal back, and a decimal comma is a number', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const box = page.locator('[data-figure="hours_done"]').getByLabel('Goal');
  // 120, then Backspace three times: on the way the box reads 12 and 1, which must not stay in the draft
  await box.click();
  await box.press('End');
  for (let i = 0; i < 3; i++) await box.press('Backspace');
  await expect(box).toHaveValue('');
  expect(await draft(page), 'FIGURES: AN EMPTY BOX KEEPS THE LIVE GOAL, NOT THE LAST NUMBER TYPED').toEqual({});
  await box.pressSequentially('12,5');
  await expect(page.locator('[data-figure="hours_done"]').getByRole('alert')).toHaveCount(0);
  expect((await draft(page))['metrics.goals'].hours_done.value, 'FIGURES: A DECIMAL COMMA IS A NUMBER').toBe(12.5);
});

test('a figure with no goal keeps "lower is better" as chosen before its goal is typed', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const visits = page.locator('[data-figure="visits"]');
  await expect(visits.locator('[data-source]')).toHaveText('No goal');
  await visits.getByLabel('Better when').selectOption('less');
  await expect(visits.getByLabel('Better when')).toHaveValue('less');
  await visits.getByLabel('Goal').fill('5');
  expect((await draft(page))['metrics.goals'].visits, 'FIGURES: THE CHOICE MADE BEFORE THE GOAL IS KEPT').toEqual({ value: 5, warn: null, better: 'less' });
});

test('a goal the kernel would refuse is said beside it and stays out', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const sessions = page.locator('[data-figure="sessions"]');
  // 40 with 30 acceptable, turned to lower is better: 30 is on the wrong side
  await sessions.getByLabel('Better when').selectOption('less');
  await expect(sessions.getByRole('alert')).toHaveText('Lower is better, so "still acceptable up to" is at least the goal: this one is not kept.');
  expect(await draft(page), 'FIGURES: A GOAL ON THE WRONG SIDE STAYS OUT').toEqual({});
  await sessions.getByLabel('Better when').selectOption('more');
  await sessions.getByLabel('Goal').fill('-1');
  await expect(sessions.getByRole('alert')).toHaveText('A goal is between 0 and 1,000,000,000,000: this one is not kept.');
  expect(await draft(page)).toEqual({});
});

for (const width of WIDTHS)
  test(`the figures page fits at ${width}px`, async ({ page }) => {
    await open(page, FIXTURES, FIGURES, width);
    await expect(page.locator('[data-figure]')).toHaveCount(4);
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('product build: GET /v1/metrics is not on main yet, so the page says not connected and shows no figure', async ({ page }) => {
  let asked = false;
  await page.route('**/v1/metrics', (r) => ((asked = true), r.fulfill({ json: { items: [] } })));
  await open(page, LIVE, FIGURES, 1280);
  await expect(page.locator('[data-state="not-connected"]'), 'FIGURES: NOT CONNECTED UNTIL THE ROUTE LANDS').toContainText('GET /v1/metrics');
  await expect(page.locator('[data-figure]')).toHaveCount(0);
  expect(asked, 'the product build never asks a route that has not landed').toBe(false);
});

test('while the saved goals cannot be read, the agency\'s own goals still show, and nothing can be edited', async ({ page }) => {
  await page.route(/settings-explain-goals/, (r) => r.abort());
  await open(page, FIXTURES, FIGURES, 1280);
  const hours = page.locator('[data-figure="hours_done"]');
  await expect(hours.locator('[data-source]'), 'FIGURES: THE AGENCY\'S GOAL SHOWS WHILE ITS SAVED GOALS ARE NOT READ').toHaveText('Your goal');
  await expect(hours.getByLabel('Goal')).toHaveValue('120');
  await expect(hours.getByLabel('Goal')).toBeDisabled();
  await expect(page.locator('[data-state="read-only"]')).toContainText('could not be read');
});

test('a goal typed back to its saved value leaves the draft, whatever the saved goal\'s key order', async ({ page }) => {
  await open(page, FIXTURES, FIGURES, 1280);
  const box = page.locator('[data-figure="hours_done"]').getByLabel('Goal');
  await box.fill('45');
  await box.fill('120');
  expect(await draft(page), 'FIGURES: THE SAVED GOAL AGAIN IS NO CHANGE').toEqual({});
});

test('while the saved goals are still being read, the note says so, not that they failed', async ({ page }) => {
  await page.route(/settings-explain-goals/, async (r) => (await new Promise((ok) => setTimeout(ok, 1500)), r.continue()));
  await open(page, FIXTURES, FIGURES, 1280);
  await expect(page.locator('[data-state="read-only"]'), 'FIGURES: LOADING IS NOT A FAILURE').toHaveText('Reading your saved goals…');
  await expect(page.locator('[data-state="read-only"]')).toHaveCount(0);
});
