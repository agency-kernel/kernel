import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Filters tab of Look & words (board L1): the filters above a list as people see them, the chosen one's settings
// beside them. Name per language, place and "remove from this list" are saved to the screen overlay draft.
const T1 = '00000000-0000-4000-8000-00000000a001';
const FILTERS = `#/agency/${T1}/filters`;
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const json = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));
const shown = (page: Page) => page.getByTestId('shown').locator('[data-filter]');
const bar = (d: { nodes?: { page: string; node: string; hide_fields?: string[] }[] }) => d.nodes?.find((e) => e.page === 'page.learners' && e.node === 'filters');

test('the Filters tab sits in Look & words, and the product build reads the chosen list', async ({ page }) => {
  const asked: string[] = [];
  await page.route('**/v1/screen-overlays**', (r) => {
    const u = new URL(r.request().url());
    asked.push(u.pathname + u.search);
    return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? json('screen-overlays') : json('screen-route.learners') });
  });
  await open(page, LIVE, FILTERS, 1280);
  await expect(page.getByRole('navigation', { name: 'Look & words' }).getByRole('link', { name: 'Filters' })).toHaveAttribute('aria-current', 'page');
  await expect(shown(page)).toHaveText(['Level', 'Status']);
  expect(asked).toContain('/v1/screen-overlays/route.learners?platform=web&locale=en');
});

test('a filter taken off the list is folded under Not shown and can be put back; the draft holds it', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await expect(shown(page)).toHaveText(['Level']);
  await expect(page.getByTestId('not-shown')).toContainText('Status');
  expect(bar(await draft(page)), 'filters: remove hides the filter in the draft').toMatchObject({ hide_fields: ['status'] });
  await page.getByRole('button', { name: 'Put it back on this list' }).click();
  await expect(shown(page)).toHaveText(['Level', 'Status']);
});

test('the last filter shown cannot be removed, as a bar with none left shows them all', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await shown(page).filter({ hasText: 'Level' }).click();
  await expect(page.getByRole('button', { name: 'Remove from this list' }), 'filters: the last filter is kept').toBeDisabled();
  await expect(page.getByText('A list keeps at least one filter')).toBeVisible();
  expect(bar(await draft(page))).toMatchObject({ hide_fields: ['status'] });
});

test('moving a filter earlier changes its place, saved as the bar order', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await expect(page.getByRole('button', { name: 'Move later' })).toBeDisabled();
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(shown(page)).toHaveText(['Status', 'Level']);
  expect(bar(await draft(page))).toMatchObject({ field_order: ['status', 'level'] });
});

test('a filter is renamed per language, the pack name shown until then', async ({ page }) => {
  await open(page, FIXTURES, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Level' }).click();
  const name = page.getByLabel('Name people see');
  await expect(name).toHaveAttribute('placeholder', 'Level');
  await name.fill('School year');
  await name.blur();
  await expect(shown(page)).toHaveText(['School year', 'Status']);
  expect((await draft(page)).labels.en['field.learner.level']).toBe('School year');
});

// A server that keeps the draft and checks its version, `delay` ms before each answer (as on the Forms tab).
async function server(page: Page, delay: number) {
  const o = json('screen-overlays');
  const puts: { version: number; draft: { labels: Record<string, Record<string, string>> } & Parameters<typeof bar>[0] }[] = [];
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : json('screen-route.learners') });
    const body = r.request().postDataJSON();
    puts.push(body);
    await new Promise((d) => setTimeout(d, delay));
    if (body.version !== o.version) return r.fulfill({ status: 409, json: { code: 'record.stale' } });
    Object.assign(o, { draft: body.draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  const bump = () => (o.version += 1);
  return { puts, bump, last: () => puts[puts.length - 1]?.draft };
}

test('a name typed, then a move during its save: both are kept, and the field shows the saved name', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  const name = page.getByLabel('Name people see');
  await name.fill('State');
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(shown(page)).toHaveText(['State', 'Level']);
  expect(srv.puts.map((p) => p.version), 'filters: each change is planned on the newest answer').toEqual([3, 4]);
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(name, 'filters: the field shows the saved name').toHaveValue('State');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test("after a colleague's save the tab reads the screens again and says so; the change made again is kept", async ({ page }) => {
  const srv = await server(page, 0);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  srv.bump();
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(page.getByRole('alert'), 'filters: a stale save is said').toHaveText(/Someone else saved changes/);
  await expect(shown(page)).toHaveText(['Level', 'Status']);
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(shown(page)).toHaveText(['Status', 'Level']);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a move skips the filters taken off the list', async ({ page }) => {
  const o = json('screen-overlays');
  const sc = json('screen-route.learners');
  sc.elements.children.find((e: { id: string }) => e.id === 'filters').fields.push({ name: 'mode', key: 'field.learner.mode', required: false, internal: false });
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : sc });
    Object.assign(o, { draft: r.request().postDataJSON().draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await shown(page).filter({ hasText: 'Mode' }).click();
  await page.getByRole('button', { name: 'Move earlier' }).click();
  await expect(shown(page), 'filters: a move skips removed filters').toHaveText(['Mode', 'Level']);
});

test('Remove pressed twice while its save waits hides the filter once', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Status' }).click();
  const remove = page.getByRole('button', { name: 'Remove from this list' });
  await remove.click();
  await remove.click();
  await expect.poll(() => srv.puts.length).toBe(2);
  await expect(page.getByTestId('not-shown')).toContainText('Status');
  expect(bar(srv.last())?.hide_fields, 'filters: a name is hidden once').toEqual(['status']);
});

for (const w of WIDTHS)
  test(`the Filters tab fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, FILTERS, w);
    await expect(shown(page).first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('both filters removed while the first is saved: one stays shown', async ({ page }) => {
  const srv = await server(page, 400);
  await open(page, LIVE, FILTERS, 1280);
  await shown(page).filter({ hasText: 'Level' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await shown(page).filter({ hasText: 'Status' }).click();
  await page.getByRole('button', { name: 'Remove from this list' }).click();
  await expect.poll(() => srv.puts.length).toBe(2);
  await expect.poll(() => bar(srv.last())?.hide_fields, { message: 'filters: one filter stays shown' }).toEqual(['level']);
  await expect(shown(page)).toHaveText(['Status']);
});
