import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from '../console.ts';

// A list's own filter (ADR 039): its values, start value and lock. The values to start with are those the server
// lists for the field (only a field the list takes, so far).
const T1 = '00000000-0000-4000-8000-00000000a001';
const FILTERS = `#/agency/${T1}/filters`;
type Item = { id: string; field: string; values?: unknown; default?: unknown; locked?: boolean; op?: string };
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const items = async (page: Page): Promise<Item[] | undefined> => (await draft(page))?.filters?.[0]?.items;
const json = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));
const shown = (page: Page) => page.getByTestId('shown').locator('[data-filter]');
const add = async (page: Page, label: string) => {
  await page.getByLabel('Add a filter').selectOption({ label });
  await page.getByRole('button', { name: 'Add', exact: true }).click();
};
const [mode, last] = [(page: Page) => page.getByLabel('Values people can choose'), async (page: Page) => (await items(page))?.at(-1)];

test('a start value is ticked from the values; the lock needs one, says it is no access rule, and goes with it', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Mode');
  await shown(page).filter({ hasText: 'Mode' }).click();
  const lock = page.getByLabel('Locked: people cannot clear what it starts with');
  await expect(lock, 'filters-values: no lock without a start value').toBeDisabled();
  await page.getByTestId('start').getByLabel('online').check();
  await expect.poll(async () => (await last(page))?.default, { message: 'filters-values: a ticked value is the start value' }).toEqual(['online']);
  await lock.check();
  await expect.poll(async () => (await last(page))?.locked).toBe(true);
  await expect(page.getByText('A locked filter is not an access rule')).toBeVisible();
  await page.getByTestId('start').getByLabel('online').uncheck();
  await expect.poll(async () => await last(page), { message: 'filters-values: a lock with nothing to start with goes' }).not.toHaveProperty('locked');
});

test('one value to start with stays when the operator takes one; a look that does not choose offers no values', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Mode');
  await shown(page).filter({ hasText: 'Mode' }).click();
  const ops = page.getByLabel('Which rows it keeps');
  for (const v of ['home', 'online']) await page.getByTestId('start').getByLabel(v).check();
  await ops.selectOption('eq');
  await expect.poll(async () => await last(page), { message: 'filters-values: two start values go for eq' }).not.toHaveProperty('default');
  await ops.selectOption('in');
  await page.getByTestId('start').getByLabel('home').check();
  await ops.selectOption('eq');
  await expect.poll(async () => (await last(page))?.default, { message: 'filters-values: one start value stays for eq' }).toBe('home');
  await add(page, 'Birth date');
  await shown(page).filter({ hasText: 'Birth date' }).click();
  await expect(mode(page), 'filters-values: a look that does not choose offers no values').toHaveCount(0);
});

test('a field the list does not take yet says its values come once it is published', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Email');
  await shown(page).filter({ hasText: 'Email' }).click();
  await page.getByLabel('How it looks').selectOption({ label: 'A list to choose from' });
  await expect(page.getByTestId('start').getByRole('status'), 'filters-values: a field not taken yet is said').toHaveText('Before this filter is published, only someone who may publish the agency\'s filters sees its values.');
  await expect(mode(page).locator('option'), 'filters-values: in use is offered on an own field').toHaveText(['All its values', 'Only those in use']);
  await mode(page).selectOption({ label: 'Only those in use' });
  await expect.poll(async () => (await last(page))?.values, { message: 'filters-values: the values chosen are saved' }).toBe('in_use');
  await page.getByLabel('How it looks').selectOption({ label: 'A box to type in' });
  await expect.poll(async () => await last(page), { message: 'filters-values: a text box drops the values in use chosen' }).not.toHaveProperty('values');
});

async function server(page: Page, items?: unknown[], status = 200) {
  const asked: string[] = [];
  const o = json('screen-overlays');
  if (items) o.draft = { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items }] };
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : json('screen-route.learners') });
    if (status !== 200) return r.fulfill({ status, json: { code: 'internal' } });
    Object.assign(o, { draft: r.request().postDataJSON().draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  const cat = json('filter-catalogue.learner');
  cat.filters.push({ ...cat.filters[0], field: 'consent', label: 'Consent', looks: ['yes_no'], operators: ['eq'] });
  cat.filters.push({ ...cat.filters[0], field: 'site_id.kind', label: 'Kind', group: 'linked' });
  await page.route('**/v1/filter-catalogue/**', (r) => r.fulfill({ json: cat }));
  await page.route('**/v1/records/learner/values**', (r) => {
    const u = new URL(r.request().url());
    asked.push(u.search);
    const v = json('filter-values.learner')[u.searchParams.get('field') ?? ''];
    return v ? r.fulfill({ json: { values: v, more: false } }) : r.fulfill({ status: 400, json: { code: 'list.not_filterable' } });
  });
  return { asked, first: () => o.draft.filters?.[0]?.items as Item[] | undefined };
}

test('the live build asks the values of the field, and draws a stored start value it does not answer', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in', default: ['adult'], locked: true }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByTestId('start').getByRole('checkbox')).toHaveCount(4);
  await expect(page.getByTestId('start').getByLabel('adult'), 'filters-values: a stored start value is drawn').toBeChecked();
  expect(srv.asked).toEqual(['?field=level']);
});

test('a yes or no filter starts with a yes or a no, kept with its lock through other edits', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_consent_a', field: 'consent', look: 'yes_no', op: 'eq', default: true, locked: true }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByRole('combobox', { name: 'Starts with' })).toHaveValue('true');
  await page.getByLabel('Put it under More filters').click();
  await expect.poll(() => srv.first()?.[0], { message: 'filters-values: a yes start and its lock stay' }).toMatchObject({ place: 'more', default: true, locked: true });
  await page.getByRole('combobox', { name: 'Starts with' }).selectOption({ label: 'No' });
  await expect.poll(() => srv.first()?.[0]?.default, { message: 'filters-values: a no is saved as chosen' }).toBe(false);
  await page.getByRole('combobox', { name: 'Starts with' }).selectOption({ label: 'Nothing' });
  await expect.poll(() => srv.first()?.[0], { message: 'filters-values: nothing to start a yes or no with clears it' }).not.toHaveProperty('default');
});

test('a stored period keeps its start value and lock, and both go with a look of another shape', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_birth_date_a', field: 'birth_date', look: 'dates', op: 'range', default: { from: '2010-01-01' }, locked: true }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByText('A locked filter is not an access rule'), 'filters-values: a stored range counts as a start value').toBeVisible();
  await expect(page.getByText('It keeps the start value it has')).toBeVisible();
  await page.getByLabel('How it looks').selectOption('date_shortcuts');
  await expect.poll(() => srv.first()?.[0], { message: 'filters-values: a start of another shape goes' }).toEqual({ id: 'f_birth_date_a', field: 'birth_date', look: 'date_shortcuts', op: 'relative' });
});

test('a stored look the page would not offer is shown as itself', async ({ page }) => {
  await server(page, [{ id: 'f_region_a', field: 'site_id.region', look: 'list', op: 'in', values: { pick: ['north'] } }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByLabel('Add a filter')).toBeVisible(); // the catalogue is read
  await expect(page.getByLabel('How it looks'), 'filters-values: a stored look shows as itself').toHaveValue('list');
});

test('a linked choice asks the route nothing; picked values stored are the only ones to start with, kept by a choosing look', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_kind_a', field: 'site_id.kind', look: 'chips', op: 'in' }, { id: 'f_mode_a', field: 'mode', look: 'chips', op: 'in', values: { pick: ['home'] } }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByText('A start value can be set here later.'), 'filters-values: a linked choice waits for its values').toBeVisible();
  await shown(page).filter({ hasText: 'Mode' }).click();
  await expect(page.getByTestId('start').getByRole('checkbox'), 'filters-values: only picked values start it').toHaveCount(1);
  await page.getByLabel('How it looks').selectOption('list');
  await expect.poll(() => srv.first()?.[1], { message: 'filters-values: a choosing look keeps the picked values' }).toMatchObject({ look: 'list', values: { pick: ['home'] } });
  expect(srv.asked).toEqual([]);
});

test('a typed start value stays in its box when the save is refused', async ({ page }) => {
  await server(page, [{ id: 'f_email_a', field: 'email', look: 'text', op: 'contains' }], 500);
  await open(page, LIVE, FILTERS, 1280);
  const box = page.getByRole('textbox', { name: 'Starts with' });
  await box.fill('example');
  await box.press('Tab');
  await expect(page.getByText(/internal/).first()).toBeVisible();
  await expect(box, 'filters-values: a refused save keeps the start typed').toHaveValue('example');
});

test('a look that does not choose keeps no values in use', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_email_a', field: 'email', look: 'list', op: 'in', values: 'in_use' }]);
  await open(page, LIVE, FILTERS, 1280);
  await page.getByLabel('How it looks').selectOption({ label: 'A box to type in' });
  await expect.poll(() => srv.first()?.[0], { message: 'filters-values: a typed look keeps no values in use' }).not.toHaveProperty('values');
});

test('a typed start value is saved trimmed, then shown as saved, and kept through an operator change', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_email_a', field: 'email', look: 'text', op: 'contains' }]);
  await open(page, LIVE, FILTERS, 1280);
  const box = page.getByRole('textbox', { name: 'Starts with' });
  await box.fill('  example  ');
  await box.press('Tab');
  await expect.poll(() => srv.first()?.[0]?.default, { message: 'filters-values: a typed start is saved trimmed' }).toBe('example');
  await expect(box, 'filters-values: the box shows the start as saved').toHaveValue('example');
  await page.getByLabel('Which rows it keeps').selectOption('eq');
  await expect.poll(() => srv.first()?.[0]).toMatchObject({ op: 'eq', default: 'example' });
});

test('an unsaved typed start value stays through an operator change', async ({ page }) => {
  const srv = await server(page, [{ id: 'f_email_a', field: 'email', look: 'text', op: 'contains' }]);
  let refused = 0; // the first save is refused, the operator change after it saved
  await page.route('**/v1/screen-overlays/draft', (r) => (r.request().method() === 'PUT' && refused++ === 0 ? r.fulfill({ status: 500, json: { code: 'internal' } }) : r.fallback()));
  await open(page, LIVE, FILTERS, 1280);
  const box = page.getByRole('textbox', { name: 'Starts with' });
  await box.fill('example');
  await box.press('Tab');
  await expect(page.getByText(/internal/).first()).toBeVisible();
  await page.getByLabel('Which rows it keeps').selectOption('eq');
  await expect.poll(() => srv.first()?.[0]?.op).toBe('eq');
  await expect(box, 'filters-values: an operator change keeps the unsaved start').toHaveValue('example');
});

test('a stored pick on a linked text is shown as picked', async ({ page }) => {
  await server(page, [{ id: 'f_region_a', field: 'site_id.region', look: 'list', op: 'in', values: { pick: ['north'] } }]);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByLabel('Values people can choose'), 'filters-values: a stored pick is shown').toHaveValue('pick');
});
