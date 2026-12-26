import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Screens page (ADR 030, owner's design 21 Dec): the screen list with a changed mark, audience chips that pick
// the preview's role, a live preview per device and language, the draft counter that leads to Changes & publish,
// and one row per element: kind, up and down, a text per language and a switch locked where hiding is not allowed.
const T1 = '00000000-0000-4000-8000-00000000a001';
const SCREENS = `#/tenant/${T1}/screens`;
const draft = (page: Page) =>
  page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const columns = (page: Page) => page.getByTestId('preview').locator('[data-node="list"] th').allInnerTexts();

const fixture = (name: string) =>
  JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));

test('the product build reads the server with the token; device pills follow the pack platforms', async ({ page }) => {
  const asked: { url: string; auth: string | null }[] = [];
  // The server's shape (crates/server/src/screens.rs doc_json): roles and platforms beside the documents.
  const doc = { ...fixture('screen-overlays'), platforms: ['web'] };
  delete doc.terms;
  await page.route('**/v1/screen-overlays**', (r) => {
    asked.push({ url: r.request().url(), auth: r.request().headers()['authorization'] ?? null });
    const path = new URL(r.request().url()).pathname;
    return r.fulfill({ json: path === '/v1/screen-overlays' ? doc : fixture('screen-route.learners') });
  });
  await open(page, LIVE, SCREENS, 1280);
  await expect(page.getByRole('navigation', { name: 'Screens', exact: true }).locator('[data-route="route.learners"]')).toBeVisible();
  const devices = page.getByRole('group', { name: 'Device' });
  await expect(devices.getByRole('button')).toHaveText(['Desktop']);
  expect(asked.every((a) => a.auth === 'Bearer test-token')).toBe(true);
  const screen = asked.find((a) => new URL(a.url).pathname === '/v1/screen-overlays/route.learners');
  expect(new URL(screen!.url).searchParams.get('platform')).toBe('web');
  await expect(page.locator('[data-state="not-connected"]')).toHaveCount(0);
});

test('the product build shows the server refusal code', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ status: 403, json: { code: 'access.denied' } }));
  await open(page, LIVE, SCREENS, 1280);
  await expect(page.getByText('access.denied')).toBeVisible();
});

test('screen list with a changed mark; the preview applies the draft', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const list = page.getByRole('navigation', { name: 'Screens', exact: true });
  await expect(list.locator('[data-route="route.learners"]')).toContainText('changed');
  await expect(list.locator('[data-route="route.reports"]')).not.toContainText('changed');
  // group_id is hidden in the fixture's draft
  expect(await columns(page)).toEqual(['Last name', 'First name', 'Level', 'Mode', 'Status']);
});

test('plain words: a screen goes by its name, a block by its kind, and the ids wait under Details', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const list = page.getByRole('navigation', { name: 'Screens', exact: true });
  await expect(list.locator('[data-route="route.learners"]')).toContainText('Learner');
  const els = page.getByRole('region', { name: 'Elements' });
  await expect(els.getByRole('heading', { level: 2 })).toHaveText('Learner · EN');
  for (const kind of ['Filters', 'List', 'Form']) await expect(els.getByRole('switch', { name: `Show ${kind}`, exact: true })).toBeVisible();
  // No id and no "pack" or "draft" in what people read; support's names open under Details.
  const shown = await page.locator('main').innerText();
  for (const word of ['page.learners', 'route.learners', 'pack', 'draft', 'enrol']) expect(shown, word).not.toContain(word);
  expect(shown).not.toMatch(/\b\w+_\w+\b/);
  await els.locator('.el-head').getByText('Details', { exact: true }).click();
  await expect(els.getByText('Name for support: page.learners, route.learners')).toBeVisible();
});

test('sections of one kind are told apart: numbered in page order, each with its id under Details', async ({ page }) => {
  // A screen like the shipped Reports page: several forms and lists, two forms without fields.
  const screen = fixture('screen-route.learners');
  const form = (id: string) => ({ id, block: 'form', draft: null, children: [], fields: [] });
  screen.elements.children.push(form('send_back_form'), form('reopen_form'), { ...screen.elements.children[1], id: 'archive', draft: null });
  await page.route('**/v1/screen-overlays**', (r) =>
    r.fulfill({ json: new URL(r.request().url()).pathname === '/v1/screen-overlays' ? fixture('screen-overlays') : screen }),
  );
  await open(page, LIVE, SCREENS, 1280);
  const els = page.getByRole('region', { name: 'Elements' });
  await expect(els.locator('.el-row .el-name').filter({ hasText: /^(Form|List|Filters)/ })).toHaveText(['Filters', 'List 1', 'Form 1', 'Form 2', 'Form 3', 'List 2']);
  const row = els.locator('[data-el="root/reopen_form"]');
  await row.getByText('Details', { exact: true }).click();
  await expect(row.getByText('Name for support: reopen_form')).toBeVisible();
});

for (const locale of ['en', 'fr'])
  test(`plain words in ${locale}: no id, no pack or draft word on Screens or Terminology`, async ({ page }) => {
    for (const hash of [SCREENS, `#/tenant/${T1}/terminology`]) {
      await open(page, FIXTURES, hash, 1280, `?locale=${locale}`);
      await expect(page.locator('main h1')).toBeVisible();
      const shown = await page.locator('main').innerText();
      for (const word of ['pack', 'draft', 'brouillon', 'page.', 'route.', 'field.']) expect(shown, `${hash} ${word}`).not.toContain(word);
      expect(shown, hash).not.toMatch(/\b\w+_\w+\b/);
    }
  });

test('audience is a filter: a chip picks the role the preview is shown as', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const chips = page.getByRole('group', { name: 'Audience' });
  await expect(chips.getByRole('button', { name: 'All roles' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('Preview as All roles')).toBeVisible();
  await chips.getByRole('button', { name: 'tutor' }).click();
  await expect(chips.getByRole('button', { name: 'tutor' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByText('Preview as tutor')).toBeVisible();
});

test('the draft counter leads to Changes & publish', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const count = page.getByTestId('draft-count');
  await expect(count).toHaveText(/^\d+ changes? not live yet · Review$/);
  await expect(count).toHaveAttribute('href', `#/tenant/${T1}/publish`);
});

test('hide a column, move a field, and reset the screen to pack', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const els = page.getByRole('region', { name: 'Elements' });
  await els.locator('[data-el="list.level"]').getByRole('switch').click();
  expect(await columns(page)).toEqual(['Last name', 'First name', 'Mode', 'Status']);
  expect((await draft(page)).nodes).toEqual([{ page: 'page.learners', node: 'list', hide_fields: ['group_id', 'level'] }]);
  await els.locator('[data-el="list.first_name"]').getByRole('button', { name: 'Move First name up' }).click();
  expect(await columns(page)).toEqual(['First name', 'Last name', 'Mode', 'Status']);
  await els.getByRole('button', { name: 'Back to the standard screen' }).click();
  expect((await draft(page)).nodes).toEqual([]);
});

test('an entry made for a target survives a general change and the reset to the standard screen (orch #144)', async ({ page }) => {
  // a change for tutors only, beside the general one (ADR 030 applies_when): the page shows and edits the general one
  const forTutors = { page: 'page.learners', node: 'list', applies_when: { audience: ['tutor', 'admin'], mode: 'online' }, hide_fields: ['mode'] };
  await page.addInitScript(
    ([k, d]) => sessionStorage.setItem(k, d),
    [`console.screens.draft.${T1}`, JSON.stringify({ ...fixture('screen-overlays').draft, nodes: [forTutors, { page: 'page.learners', node: 'list', hide_fields: ['group_id'] }] })],
  );
  await open(page, FIXTURES, SCREENS, 1280);
  const els = page.getByRole('region', { name: 'Elements' });
  // the general entry is the one shown: Mode, hidden for tutors only, is still a column here
  await expect(page.getByTestId('preview').locator('[data-node="list"] th'), 'screens: the preview shows the general entry').toHaveText(['Last name', 'First name', 'Level', 'Mode', 'Status']);
  await els.locator('[data-el="list.level"]').getByRole('switch').click();
  await expect(page.getByTestId('preview').locator('[data-node="list"] th')).toHaveText(['Last name', 'First name', 'Mode', 'Status']);
  expect((await draft(page)).nodes, 'screens: a general change keeps the entry for a target').toEqual([forTutors, { page: 'page.learners', node: 'list', hide_fields: ['group_id', 'level'] }]);
  await els.getByRole('button', { name: 'Back to the standard screen' }).click();
  expect((await draft(page)).nodes, 'screens: the reset keeps the entry for a target').toEqual([forTutors]);
});

test('an entry for a target is one change of its own, beside the general entry of the same element', async ({ page }) => {
  const live = fixture('screen-overlays').live;
  const nodes = [{ page: 'page.learners', node: 'list', hide_fields: ['group_id'] }, { page: 'page.learners', node: 'list', applies_when: { role: 'tutor' }, hide_fields: ['mode'] }];
  await page.addInitScript(([k, d]) => sessionStorage.setItem(k, d), [`console.screens.draft.${T1}`, JSON.stringify({ ...live, nodes })]);
  await open(page, FIXTURES, SCREENS, 1280);
  await expect(page.getByTestId('draft-count'), 'screens: an entry for a target is a change of its own').toHaveText('2 changes not live yet · Review');
});

test('a required field of a form is locked visible; a whole block can be hidden', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const els = page.getByRole('region', { name: 'Elements' });
  const req = els.locator('[data-el="enrol.first_name"]');
  await expect(req).toContainText('Required: can be renamed, not hidden');
  await expect(req.getByRole('switch')).toHaveAttribute('aria-disabled', 'true');
  await req.getByRole('switch').click({ force: true });
  await expect(req.getByRole('switch')).toHaveAttribute('aria-checked', 'true');
  await els.locator('[data-el="root/filters"]').getByRole('switch').click();
  await expect(page.getByTestId('preview').locator('[data-node="filters"]')).toHaveCount(0);
});

test('a field the previewed role cannot read is locked: access rule, never shown here', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  const email = page.getByRole('region', { name: 'Elements' }).locator('[data-el="enrol.email"]');
  await expect(email.getByRole('switch')).not.toHaveAttribute('aria-disabled', 'true');
  await page.getByRole('group', { name: 'Audience' }).getByRole('button', { name: 'tutor' }).click();
  await expect(email).toContainText("Not visible to tutor: access rule, can't be shown here");
  await expect(email.getByRole('switch')).toHaveAttribute('aria-disabled', 'true');
  await expect(email.getByRole('switch')).toHaveAttribute('aria-checked', 'false');
});

test('a text per language: the French override shows in the French preview only', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  const box = page.locator('[data-el="list.last_name"]').getByRole('textbox', { name: 'Text for Nom' });
  await box.fill('Nom de famille');
  await box.press('Enter');
  await expect(box).toHaveClass(/own/);
  await expect(page.getByTestId('preview').locator('[data-node="list"] th[data-field="last_name"]')).toHaveText('Nom de famille');
  expect((await draft(page)).labels.fr['field.learner.last_name']).toBe('Nom de famille');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(page.getByTestId('preview').locator('[data-node="list"] th[data-field="last_name"]')).toHaveText('Last name');
});

test('clicking a column in the preview selects its row', async ({ page }) => {
  await open(page, FIXTURES, SCREENS, 1280);
  await page.getByTestId('preview').locator('[data-node="list"] th[data-field="mode"] button').click();
  const row = page.locator('[data-el="list.mode"]');
  await expect(row).toHaveClass(/selected/);
  await expect(row.getByRole('textbox')).toBeFocused();
});

for (const width of WIDTHS)
  test(`phone and desktop preview, no sideways scroll at ${width}`, async ({ page }) => {
    await open(page, FIXTURES, SCREENS, width);
    await page.getByRole('group', { name: 'Device' }).getByRole('button', { name: 'Phone' }).click();
    await expect(page.getByTestId('preview')).toHaveClass(/mobile/);
    expect(await noSidewaysScroll(page)).toBe(true);
  });
