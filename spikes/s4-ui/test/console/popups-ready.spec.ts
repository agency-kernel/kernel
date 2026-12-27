// Ready-made popups (bo-popup-builder): the pack's popups, from GET /v1/popups `pack`, each switched off by its id in
// the draft's `off`; one the pack locks stays on. The server refuses a document whose `off` holds a locked or unknown id,
// so the page never saves one. The product build against mocked endpoints.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const read = (f: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${f}.json`, import.meta.url), 'utf8'));
const PACK = [
  { id: 'tips', title: 'Tips for a first week', locked: false },
  { id: 'rules', title: 'House rules', locked: true },
  { id: 'news', title: null, locked: false },
];

/** Serves the popups with `pack` and `off`; returns the drafts that were saved. */
async function serve(page: Page, off?: string[], pack: unknown[] = PACK) {
  const docs = read('popups');
  docs.pack = pack;
  if (off) docs.draft.off = off;
  docs.live = structuredClone(docs.draft);
  const saved: Record<string, unknown>[] = [];
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: read('settings-access') }));
  await page.route('**/v1/popups**', (r) => {
    if (r.request().method() === 'GET') return r.fulfill({ json: docs });
    const draft = r.request().postDataJSON().draft;
    saved.push(draft);
    return r.fulfill({ json: { ...docs, draft, version: docs.version + 1 } });
  });
  await open(page, LIVE, `#/agency/${T1}/popups`, 1280);
  return saved;
}
const ready = (page: Page) => page.locator('[data-section="ready-made"]');
const save = (page: Page) => page.locator('[data-section="save"]').getByRole('button', { name: 'Save', exact: true });

test('a ready-made popup is switched off by its id, and ticking it back is no change', async ({ page }) => {
  const saved = await serve(page);
  const tips = ready(page).getByLabel('Tips for a first week');
  await expect(tips).toBeChecked();
  await tips.uncheck();
  await tips.check();
  await expect(save(page), 'TICKING IT BACK IS A CHANGE').toBeDisabled();
  await tips.uncheck();
  await ready(page).getByLabel('Popup without a title').uncheck();
  await save(page).click();
  await expect.poll(() => saved.length).toBe(1);
  expect(saved[0].off, 'NOT SWITCHED OFF BY ID').toEqual(['news', 'tips']);
});

test('one switched off reads unticked; ticked again, `off` is taken away', async ({ page }) => {
  const saved = await serve(page, ['tips']);
  await expect(ready(page).getByLabel('Tips for a first week')).not.toBeChecked();
  await ready(page).getByLabel('Tips for a first week').check();
  await save(page).click();
  await expect.poll(() => saved.length).toBe(1);
  expect('off' in saved[0], 'AN EMPTY OFF LIST IS SENT').toBe(false);
});

test('one the platform locks stays on and cannot be unticked', async ({ page }) => {
  await serve(page, ['rules']);
  const rules = ready(page).locator('[data-ready="rules"]');
  await expect(rules.getByRole('checkbox'), 'A LOCKED ONE READS OFF').toBeChecked();
  await expect(rules.getByRole('checkbox')).toBeDisabled();
  await expect(rules).toContainText('(always shown)');
});

test('with no ready-made popup, the section is not there', async ({ page }) => {
  const docs = read('popups');
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: read('settings-access') }));
  await page.route('**/v1/popups**', (r) => r.fulfill({ json: docs }));
  await open(page, LIVE, `#/agency/${T1}/popups`, 1280);
  await expect(page.locator('[data-section="popups"]')).toBeVisible();
  await expect(ready(page)).toHaveCount(0);
});

for (const [why, off] of [['now locked', ['rules', 'tips']], ['no longer there', ['gone', 'tips']]] as const)
  test(`a switched-off id that is ${why} is left out of the save, and the old draft can be saved`, async ({ page }) => {
    const saved = await serve(page, [...off]);
    await expect(ready(page).locator('[data-ready-stuck]')).toContainText('(1)');
    await expect(save(page), 'AN OLD DRAFT WITH IT CANNOT BE SAVED').toBeEnabled();
    await save(page).click();
    await expect.poll(() => saved.length).toBe(1);
    expect(saved[0].off, 'A STUCK ID IS SAVED').toEqual(['tips']);
    await expect(ready(page).locator('[data-ready-stuck]')).toHaveCount(0);
    await expect(save(page)).toBeDisabled();
  });

test('when the app has no ready-made popup left, one still switched off is still said and saved away', async ({ page }) => {
  const saved = await serve(page, ['gone'], []);
  await expect(ready(page).locator('[data-ready-stuck]'), 'NOTHING SAYS WHY SAVE IS OFFERED').toBeVisible();
  await save(page).click();
  await expect.poll(() => saved.length).toBe(1);
  expect('off' in saved[0], 'A STUCK ID IS SAVED').toBe(false);
});
