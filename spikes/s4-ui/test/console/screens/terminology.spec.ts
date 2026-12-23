import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Terminology page (ADR 030 decision 10, owner's design artboard 16): the agency's word, singular and plural,
// per pack-declared term and language; surfaces it applies on; a preview with the replaced word marked; reset per
// term; every change saved to the draft.
const T1 = '00000000-0000-4000-8000-00000000a001';
const TERMS = `#/tenant/${T1}/terminology`;
const draft = (page: Page) =>
  page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const term = (page: Page, id: string) => page.locator(`[data-term="${id}"]`);

const overlays = () =>
  JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/screen-overlays.json', import.meta.url), 'utf8'));

test('the product build waits for a server that answers terms', async ({ page }) => {
  const doc = overlays();
  delete doc.terms;
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: doc }));
  await open(page, LIVE, TERMS, 1280);
  await expect(page.getByRole('heading', { name: 'Terminology', level: 1 })).toBeVisible();
  await expect(page.locator('[data-state="not-connected"]')).toContainText('GET /v1/screen-overlays (terms)');
});

test('the product build shows the terms the server declares', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: overlays() }));
  await open(page, LIVE, TERMS, 1280);
  await expect(term(page, 'session').getByLabel('Singular')).toHaveAttribute('placeholder', 'session');
});

test('a word replaces the pack word as a whole word, marked in the preview, and is saved to the draft', async ({ page }) => {
  await open(page, FIXTURES, TERMS, 1280);
  const s = term(page, 'session');
  await s.getByLabel('Singular').fill('lesson');
  await s.getByLabel('Plural').fill('lessons');
  await s.getByLabel('Plural').blur();
  const preview = s.getByRole('list', { name: 'Where it shows' });
  await expect(preview).toContainText('Cancel the lesson');
  await expect(preview).toContainText('Lessons given');
  await expect(preview.locator('mark')).toHaveText(['lesson', 'Lessons']);
  expect((await draft(page)).terms).toEqual({
    session: { uses: ['back_office', 'app', 'onboarding', 'messages'], words: { en: { one: 'lesson', other: 'lessons' } } },
  });
  await expect(page.getByTestId('draft-count')).toHaveText(/changes? not live yet/);
});

test('both forms are needed; surfaces toggle; reset per term returns to the pack', async ({ page }) => {
  await open(page, FIXTURES, TERMS, 1280);
  const l = term(page, 'learner');
  await l.getByLabel('Singular').fill('student');
  await l.getByLabel('Singular').blur();
  await expect(l.locator('[data-state="incomplete"]')).toHaveText('Give both the singular and the plural.');
  expect((await draft(page))?.terms).toBeUndefined();
  await l.getByLabel('Plural').fill('students');
  await l.getByLabel('Plural').blur();
  const uses = l.getByRole('group', { name: 'Used in' });
  await uses.getByRole('button', { name: 'Messages' }).click();
  await expect(uses.getByRole('button', { name: 'Messages' })).toHaveAttribute('aria-pressed', 'false');
  expect((await draft(page)).terms.learner.uses).toEqual(['back_office', 'app', 'onboarding']);
  await l.getByRole('button', { name: 'Back to the standard word' }).click();
  expect((await draft(page)).terms).toBeUndefined();
  await expect(l.getByLabel('Singular')).toHaveValue('');
  await expect(l.getByRole('list', { name: 'Where it shows' })).toContainText('Learners');
});

test('French words per language, pack words as placeholders', async ({ page }) => {
  await open(page, FIXTURES, TERMS, 1280);
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  const s = term(page, 'session');
  await expect(s.getByLabel('Singular')).toHaveAttribute('placeholder', 'séance');
  await s.getByLabel('Singular').fill('leçon');
  await s.getByLabel('Plural').fill('leçons');
  await s.getByLabel('Plural').blur();
  await expect(s.getByRole('list', { name: 'Where it shows' })).toContainText('Annuler la leçon');
  expect((await draft(page)).terms.session.words).toEqual({ fr: { one: 'leçon', other: 'leçons' } });
});

for (const w of WIDTHS)
  test(`no sideways scroll at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, TERMS, w);
    await expect(term(page, 'learner')).toBeVisible();
    await noSidewaysScroll(page);
  });
