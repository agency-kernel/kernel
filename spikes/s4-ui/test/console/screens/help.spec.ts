import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Help page (bo-help-content, ADR 030 decision 12): the help text each audience reads in the apps, per language,
// as the agency words it; empty keeps the standard text; every change saved to the screen overlay draft. The link and
// the phone number are settings, reached from here.
const T1 = '00000000-0000-4000-8000-00000000a001';
const HELP = `#/tenant/${T1}/help`;
const draft = (page: Page) =>
  page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const audience = (page: Page, id: string) => page.locator(`[data-audience="${id}"]`);

const overlays = () =>
  JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/screen-overlays.json', import.meta.url), 'utf8'));

test('the product build waits for a server that answers help', async ({ page }) => {
  const doc = overlays();
  delete doc.help;
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: doc }));
  await open(page, LIVE, HELP, 1280);
  await expect(page.getByRole('heading', { name: 'Help', level: 1 })).toBeVisible();
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/screen-overlays (help)');
});

test('each audience shows by name with the standard text, and the link and phone lead to Settings', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: overlays() }));
  await open(page, LIVE, HELP, 1280);
  const tutor = audience(page, 'tutor');
  await expect(tutor.getByRole('heading', { name: 'Tutors' })).toBeVisible();
  const standard = overlays().help.find((h: { audience: string }) => h.audience === 'tutor').pack.en;
  await expect(tutor.getByLabel('Help text: Tutors')).toHaveAttribute('placeholder', standard);
  await expect(tutor.locator('figure')).toContainText(standard);
  await expect(page.getByTestId('help-contact').getByRole('link', { name: 'Settings, Help' })).toHaveAttribute('href', `#/tenant/${T1}/settings`);
});

test('a reworded text shows in its preview and is saved to the draft for its language only; reset returns to the standard', async ({ page }) => {
  await open(page, FIXTURES, HELP, 1280);
  const parent = audience(page, 'parent');
  await parent.getByLabel('Help text: Parents').fill('Call Nadia R. at Harbor Learning.');
  await parent.getByLabel('Help text: Parents').blur();
  await expect(parent.locator('figure')).toContainText('Call Nadia R. at Harbor Learning.');
  const before = overlays().draft.labels;
  expect((await draft(page)).labels).toEqual({ ...before, en: { ...before.en, 'help.text.parent': 'Call Nadia R. at Harbor Learning.' } });
  await expect(page.getByTestId('draft-count')).toHaveText(/changes? not live yet/);
  // the other audience keeps its standard text
  await expect(audience(page, 'tutor').getByLabel('Help text: Tutors')).toHaveValue('');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await expect(audience(page, 'parent').getByRole('heading', { name: "Parents d'élèves" })).toBeVisible();
  await expect(audience(page, 'parent').getByRole('textbox')).toHaveValue('');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await audience(page, 'parent').getByRole('button', { name: 'Back to the standard text' }).click();
  await expect(audience(page, 'parent').getByRole('textbox')).toHaveValue('');
  expect((await draft(page)).labels).toEqual(overlays().draft.labels);
});

for (const w of WIDTHS)
  test(`the Help page fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, HELP, w);
    await expect(audience(page, 'tutor')).toBeVisible();
    await noSidewaysScroll(page);
  });
