import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open } from '../console.ts';

// The Filters tab, a list's own filters (ADR 039): a filter added from the server's catalogue gives the list its own
// filters, the pack's shown ones copied in first, saved in the `filters` member of the screen overlay draft; going back
// to the pack's takes the block's entry away.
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

// The live build against a server that keeps the draft; `cat` is the catalogue (500: it fails). `asked`: what it was asked.
async function server(page: Page, cat: unknown = json('filter-catalogue.learner'), draft?: unknown) {
  const asked: string[] = [];
  const o = json('screen-overlays');
  if (draft) o.draft = draft;
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : json('screen-route.learners') });
    Object.assign(o, { draft: r.request().postDataJSON().draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  await page.route('**/v1/filter-catalogue/**', (r) => {
    asked.push(new URL(r.request().url()).pathname + new URL(r.request().url()).search);
    return cat === 500 ? r.fulfill({ status: 500, json: { code: 'internal' } }) : r.fulfill({ json: cat });
  });
  return { asked };
}

test('the live build reads the catalogue of the list', async ({ page }) => {
  const srv = await server(page);
  await open(page, LIVE, FILTERS, 1280);
  await expect(pick(page)).toBeVisible();
  expect(srv.asked, 'filters-add: the catalogue of the list is read').toEqual(['/v1/filter-catalogue/learner?locale=en']);
});

test('with no catalogue, a list of its own shows its filters and says it cannot add', async ({ page }) => {
  await server(page, 500, { format: 'screen-overlays/1', labels: {}, filters: [{ page: 'page.learners', node: 'filters', items: [{ id: 'f_level_a', field: 'level', look: 'chips', op: 'in' }] }] });
  await open(page, LIVE, FILTERS, 1280);
  await expect(shown(page)).toHaveCount(1);
  await expect(page.getByTestId('no-catalogue'), 'filters-add: no catalogue is said').toBeVisible();
});

