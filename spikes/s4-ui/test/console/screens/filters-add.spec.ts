import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open } from '../console.ts';

// The Filters tab, a list's own filters (ADR 039): a filter added from the server's catalogue gives the list its own
// filters, the pack's shown ones copied in first. Each has its look, operator, place, devices and roles, saved in the
// `filters` member of the screen overlay draft; going back to the pack's takes the block's entry away.
const T1 = '00000000-0000-4000-8000-00000000a001';
const FILTERS = `#/agency/${T1}/filters`;
type Item = { id: string; field: string; look: string; op: string; place?: string; devices?: string[]; roles?: string[]; labels?: Record<string, string> };
type Draft = { filters?: { page: string; node: string; items: Item[] }[] };
const draft = (page: Page): Promise<Draft> => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const items = async (page: Page) => (await draft(page))?.filters?.find((b) => b.page === 'page.learners' && b.node === 'filters')?.items;
const json = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));
const shown = (page: Page) => page.getByTestId('shown').locator('[data-filter]');
const pick = (page: Page) => page.getByLabel('Add a filter');
const add = async (page: Page, label: string) => {
  await pick(page).selectOption({ label });
  await page.getByRole('button', { name: 'Add', exact: true }).click();
};

test('adding a filter copies the pack filters shown, in their order, then the new one', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Site: Region');
  await expect(shown(page)).toHaveText(['Level', 'Status', 'Region']);
  const got = await items(page);
  expect(got?.map(({ id: _, ...x }) => x), 'filters-add: the pack filters are copied first').toEqual([
    { field: 'level', look: 'chips', op: 'in' },
    { field: 'status', look: 'chips', op: 'in' },
    { field: 'site_id.region', look: 'text', op: 'eq' },
  ]);
  expect(got?.map((x) => x.id)).toEqual([expect.stringMatching(/^f_level_[a-z0-9]+$/), expect.stringMatching(/^f_status_[a-z0-9]+$/), expect.stringMatching(/^f_site_id_region_[a-z0-9]+$/)]);
  await expect(page.getByTestId('draft-count'), 'filters-add: a filter block counts as a change').toHaveText('2 changes not live yet · Review');
});

test('a pack filter taken off the list is not copied', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await add(page, 'Mode');
  expect((await items(page))?.map((x) => x.field), 'filters-add: a removed pack filter stays out').toEqual(['level', 'mode']);
});

test('the catalogue shows what a list may not take with why, and leaves out what it shows', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await expect(pick(page).locator('option', { hasText: 'Health notes: not allowed, sensitive information' }), 'filters-add: a sensitive field cannot be chosen').toHaveAttribute('disabled', '');
  await expect(pick(page).locator('option', { hasText: 'Person: nothing to choose from' })).toHaveAttribute('disabled', '');
  await expect(pick(page).locator('option', { hasText: /^Level$/ }), 'filters-add: a field shown is not offered').toHaveCount(0);
  await expect.poll(() => pick(page).locator('optgroup').evaluateAll((g) => g.map((x) => x.getAttribute('label')))).toEqual(['Fields of this list', 'Fields of a linked record']);
});

test("going back to the pack's filters takes the block's entry away", async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Mode');
  await page.getByRole('button', { name: "Go back to the pack's filters" }).click();
  await expect(shown(page)).toHaveText(['Level', 'Status']);
  expect((await draft(page)).filters, 'filters-add: back to the pack removes the entry').toBeUndefined();
});

test('a list of its own fits a phone', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 375);
  await add(page, 'Site: Region');
  await expect(shown(page)).toHaveText(['Level', 'Status', 'Region']);
  expect(await noSidewaysScroll(page), 'filters-add: no sideways scroll on a phone').toBe(true);
});

// The live build against a server that keeps the draft, `delay` ms before each save's answer; `cat` is the catalogue
// (500: it fails), every field fine to filter by. `asked`: what it was asked of the catalogue.
async function server(page: Page, cat: unknown = json('filter-catalogue.learner'), draft?: unknown, delay = 0) {
  const asked: string[] = [];
  const o = json('screen-overlays');
  if (draft) o.draft = draft;
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : json('screen-route.learners') });
    const body = r.request().postDataJSON();
    await new Promise((d) => setTimeout(d, delay));
    Object.assign(o, { draft: body.draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  await page.route('**/v1/filter-catalogue/**', (r) => {
    asked.push(new URL(r.request().url()).pathname + new URL(r.request().url()).search);
    if (r.request().url().includes('/cost')) return r.fulfill({ json: { cost: 'fine' } });
    return cat === 500 ? r.fulfill({ status: 500, json: { code: 'internal' } }) : r.fulfill({ json: cat });
  });
  const first = () => (o.draft.filters as Draft['filters'])?.[0]?.items;
  return { asked, first, items: () => first()?.map((x) => x.field) };
}

test('the live build reads the catalogue of the list, and times only a field the pack does not filter by', async ({ page }) => {
  const srv = await server(page);
  await open(page, LIVE, FILTERS, 1280);
  await pick(page).selectOption({ label: 'Mode' });
  await pick(page).selectOption({ label: 'Email' });
  await expect(page.getByRole('button', { name: 'Add', exact: true })).toBeEnabled();
  expect(srv.asked, 'filters-add: only an undeclared field is timed').toEqual(['/v1/filter-catalogue/learner?locale=en', '/v1/filter-catalogue/learner/cost?field=email']);
});

test('with no catalogue, a list of its own shows its filters and says it cannot add', async ({ page }) => {
  await server(page, 500, { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items: [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in' }] }] });
  await open(page, LIVE, FILTERS, 1280);
  await expect(shown(page)).toHaveText(['Level']);
  await shown(page).click();
  await expect(page.getByTestId('no-catalogue'), 'filters-add: no catalogue is said').toBeVisible();
  await expect(page.getByText('can no longer be filtered by'), 'filters-add: no catalogue says nothing is gone').toHaveCount(0);
});

test('a field the list does not take is timed first: too slow cannot be added, slow says so', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  const button = page.getByRole('button', { name: 'Add', exact: true });
  await pick(page).selectOption({ label: 'Notes' });
  await expect(page.getByText('this filter is too slow, so it cannot be added')).toBeVisible();
  await expect(button, 'filters-add: a refused cost cannot be added').toBeDisabled();
  await expect(page.getByText('Only people who see internal fields get this filter')).toBeVisible();
  await pick(page).selectOption({ label: 'Email' });
  await expect(page.getByText('this filter is slow: the list may open more slowly')).toBeVisible();
  await expect(button).toBeEnabled();
});

test('a filter of its own is named per language, moved and removed; the last one stays', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Mode');
  await shown(page).filter({ hasText: 'Mode' }).click();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  const name = page.getByLabel('Name people see');
  await name.fill('Façon');
  await name.blur();
  await expect.poll(async () => (await items(page))?.[2].labels).toEqual({ fr: 'Façon' });
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(shown(page)).toHaveText(['Level', 'Mode', 'Status']);
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await expect(shown(page)).toHaveText(['Level']);
  await expect(page.getByRole('button', { name: 'Remove from this list' }), 'filters-add: the last own filter is kept').toBeDisabled();
  await expect(page.getByText("go back to the pack's filters instead")).toBeVisible();
});

test('a filter removed and added again gets a new id', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Mode');
  const first = (await items(page))?.[2].id;
  await shown(page).filter({ hasText: 'Mode' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await expect(shown(page)).toHaveText(['Level', 'Status']);
  await add(page, 'Mode');
  await expect.poll(async () => (await items(page))?.[2]?.id, 'filters-add: an id is never reused').not.toBe(first);
});

test('a pack rename in the draft keeps showing on the list of its own', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  const name = page.getByLabel('Name people see');
  await name.fill('Year group');
  await name.blur();
  await expect(shown(page)).toHaveText(['Year group', 'Status']);
  await add(page, 'Mode');
  await expect(shown(page), 'filters-add: a draft rename keeps showing').toHaveText(['Year group', 'Status', 'Mode']);
});

test('changes made while the first add is saved: a pack filter removed stays out, and a second add is kept', async ({ page }) => {
  const srv = await server(page, undefined, undefined, 600);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await add(page, 'Mode');
  await add(page, 'Email');
  await expect.poll(srv.items, { timeout: 8000, message: 'filters-add: a pack filter removed meanwhile stays out, two adds both kept' }).toEqual(['level', 'mode', 'email']);
});

test('a pack filter the catalogue does not offer is named when it cannot be copied', async ({ page }) => {
  const cat = json('filter-catalogue.learner');
  cat.filters = cat.filters.filter((x: { field: string }) => x.field !== 'status');
  await server(page, cat);
  await open(page, LIVE, FILTERS, 1280);
  await add(page, 'Mode');
  await expect(page.getByText('could not be copied and no longer show: Status'), 'filters-add: a pack filter not copied is named').toBeVisible();
  await add(page, 'Email');
  await expect(shown(page)).toHaveText(['Level', 'Mode', 'Email']);
  await expect(page.getByText('could not be copied and no longer show: Status'), 'filters-add: a later add keeps the filters not copied said').toBeVisible();
});

test('two filters removed during a save: the last one stays', async ({ page }) => {
  const two = [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in' }, { id: 'f_mode_a', field: 'mode', look: 'chips', op: 'in' }];
  const srv = await server(page, json('filter-catalogue.learner'), { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items: two }] }, 600);
  await open(page, LIVE, FILTERS, 1280);
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await shown(page).filter({ hasText: 'Mode' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await expect.poll(() => srv.items(), { timeout: 8000, message: 'filters-add: a save in flight keeps one own filter' }).toHaveLength(1);
  await page.waitForTimeout(1500);
  expect(srv.items(), 'filters-add: a save in flight keeps one own filter').toHaveLength(1);
});

test('no add while the cost is being asked', async ({ page }) => {
  const cat = json('filter-catalogue.learner');
  await server(page, cat);
  await page.route('**/v1/filter-catalogue/learner/cost**', async (r) => {
    await new Promise((d) => setTimeout(d, 1500));
    return r.fulfill({ json: { cost: 'fine' } });
  });
  await open(page, LIVE, FILTERS, 1280);
  await pick(page).selectOption({ label: 'Email' });
  await expect(page.getByRole('button', { name: 'Add', exact: true }), 'filters-add: no add while the cost is asked').toBeDisabled();
  await expect(page.getByRole('button', { name: 'Add', exact: true })).toBeEnabled();
});

test('a list whose every filter is shown says there is nothing left to add', async ({ page }) => {
  const cat = json('filter-catalogue.learner');
  cat.filters = cat.filters.filter((x: { field: string }) => ['level', 'status'].includes(x.field));
  await server(page, cat);
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByTestId('add-filter'), 'filters-add: an empty catalogue says so').toHaveText('Everything this list can be filtered by is already on it.');
});

test("a filter's look, operator, place, devices and roles are saved; none ticked writes none", async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Email');
  await shown(page).filter({ hasText: 'Email' }).click();
  await expect(page.getByLabel('Which rows it keeps')).toHaveValue('contains');
  await page.getByLabel('How it looks').selectOption({ label: 'A list to choose from' });
  await expect.poll(async () => (await items(page))?.[2], 'filters-add: a new look takes its first operator').toMatchObject({ look: 'list', op: 'in' });
  await page.getByLabel('Which rows it keeps').selectOption({ label: 'Those with none of the chosen values' });
  await page.getByLabel('Put it under More filters').check();
  await expect(page.getByTestId('more')).toContainText('Email');
  await page.getByTestId('devices').getByLabel('Phone').check();
  await page.getByTestId('roles').getByLabel('tutor').check();
  await expect.poll(async () => (await items(page))?.[2]).toEqual({ id: expect.stringMatching(/^f_email_/), field: 'email', look: 'list', op: 'not_in', place: 'more', devices: ['mobile'], roles: ['tutor'] });
  await page.getByTestId('devices').getByLabel('Phone').uncheck();
  await page.getByLabel('Put it under More filters').uncheck();
  await expect.poll(async () => (await items(page))?.[2], 'filters-add: empty settings are left out').toEqual({ id: expect.stringMatching(/^f_email_/), field: 'email', look: 'list', op: 'not_in', roles: ['tutor'] });
});

test('a text of a linked record is typed in: a publish takes no list of it with nothing picked', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Site: Region');
  await shown(page).filter({ hasText: 'Region' }).click();
  await expect(page.getByLabel('How it looks').locator('option'), 'filters-add: a linked text is typed in').toHaveText(['A box to type in']);
});

test('a name typed in another language is kept, even when it reads as this one', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await add(page, 'Email');
  await shown(page).filter({ hasText: 'Email' }).click();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await page.getByLabel('Name people see').fill('Email');
  await page.getByLabel('Name people see').blur();
  await expect.poll(async () => (await items(page))?.[2].labels, 'filters-add: a name typed in another language is kept').toEqual({ fr: 'Email' });
});

test('a device or role box pressed twice during a save is stored once', async ({ page }) => {
  const srv = await server(page, json('filter-catalogue.learner'), { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items: [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in' }] }] }, 600);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Level' }).click();
  await page.getByTestId('devices').getByLabel('Phone').click();
  await page.getByTestId('devices').getByLabel('Phone').click();
  await page.getByTestId('roles').getByLabel('tutor').click();
  await page.getByTestId('roles').getByLabel('tutor').click();
  await expect
    .poll(() => srv.first()?.[0], { timeout: 8000, message: 'filters-add: a box pressed twice is stored once' })
    .toMatchObject({ devices: ['mobile'], roles: ['tutor'] });
});

test('a name typed for a filter stays in its box when the save is refused', async ({ page }) => {
  await server(page, json('filter-catalogue.learner'), { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items: [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in' }] }] });
  await page.route('**/v1/screen-overlays/draft', (r) => (r.request().method() === 'GET' ? r.fallback() : r.fulfill({ status: 500, json: { code: 'internal' } })));
  await open(page, LIVE, FILTERS, 1280);
  const name = page.getByLabel('Name people see');
  await name.fill('Grade');
  await name.blur();
  await expect(page.getByText(/internal/).first()).toBeVisible();
  await expect(name, 'filters-add: a refused save keeps the name typed').toHaveValue('Grade');
});
