import { readFileSync } from 'node:fs';
import { expect, test, type Page, type Route } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// Shared lists (bo-option-lists, board F4, a tab of Forms): the agency's lists of choices, over the option_list and
// option_value records, each value in order with its wording in English and French, the archived ones marked.
const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const LISTS = `#/agency/${T1}/lists`;
const fixture = () =>
  JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/option-lists.json', import.meta.url), 'utf8'));
const row = (page: Page, code: string) => page.locator(`tr[data-value="${code}"]`);
const order = (page: Page) => page.locator('tbody tr').evaluateAll((rs) => rs.map((r) => r.getAttribute('data-value')));

/**
 * A server over the fixture: what the page sends, and the answers of the records edge (manager unless `reader`). It
 * pages as the server does: at most `cap` rows per answer whatever `limit` asks, from `offset`, with the `total`.
 */
function server(page: Page, reader = false, cap = 200) {
  const f = fixture();
  const paged = <T,>(url: URL, all: T[]) => {
    const from = Number(url.searchParams.get('offset') ?? 0);
    const n = Math.min(cap, Number(url.searchParams.get('limit') ?? cap));
    return { items: all.slice(from, from + n), total: all.length };
  };
  const sent: { method: string; path: string; body: unknown; tenant: string | null }[] = [];
  const can = { edit: !reader, archive: !reader, reactivate: !reader };
  const handle = async (r: Route) => {
    const req = r.request();
    const url = new URL(req.url());
    const body = req.postData() ? JSON.parse(req.postData()!) : undefined;
    sent.push({ method: req.method(), path: url.pathname + url.search, body, tenant: req.headers()['x-tenant'] ?? null });
    if (req.method() !== 'GET') return r.fulfill({ status: reader ? 403 : 200, json: reader ? { code: 'access.denied' } : {} });
    if (url.pathname.endsWith('/option_list')) return r.fulfill({ json: { ...paged(url, f.lists.map((l: object) => ({ ...l, _can: can }))), can: { create: !reader } } });
    const list = url.searchParams.get('f.list_id');
    const items = f.values.filter((v: { list_id: string }) => v.list_id === list).map((v: { status: string }) => ({ ...v, _can: { ...can, archive: !reader && v.status === 'active', reactivate: !reader && v.status === 'archived' } }));
    return r.fulfill({ json: { ...paged(url, items), can: { create: !reader } } });
  };
  return page.route('**/v1/records/option_**', handle).then(() => page.route('**/v1/commands/**', handle)).then(() => sent);
}

test('Forms is a menu item with the tabs Forms and Shared lists', async ({ page }) => {
  await open(page, FIXTURES, LISTS, 1280);
  await expect(page.getByRole('navigation', { name: 'Console' }).locator('[aria-current="page"]')).toHaveText('Forms');
  await expect(page.getByRole('navigation', { name: 'Forms' }).getByRole('link')).toHaveText(['Forms', 'Shared lists']);
  await expect(page.getByRole('heading', { name: 'Shared lists', level: 1 })).toBeVisible();
  // the lists save at once: no "changes not live yet" bar on this page
  await expect(page.getByTestId('change-bar')).toHaveCount(0);
});

test('the product build reads the agency lists and the values of the first, in their order, for the agency named', async ({ page }) => {
  const sent = await server(page);
  await open(page, LIVE, LISTS, 1280);
  await expect(page.getByRole('navigation', { name: 'Your lists' }).getByRole('button').filter({ hasNotText: 'New list' })).toHaveText(['Professional situation', 'School type', 'Session type']);
  await expect(page.getByRole('heading', { name: 'Professional situation', level: 2 })).toBeVisible();
  await expect(page.locator('tbody tr')).toHaveCount(5);
  expect(await order(page), 'lists: the values in their order').toEqual(['employed', 'teacher', 'student', 'job_seeker', 'retired']);
  await expect(row(page, 'employed').locator('td').nth(1)).toHaveText('Salarié');
  await expect(row(page, 'retired').locator('.chip')).toHaveText('Archived');
  await expect(page.getByTestId('archived-note')).toContainText('“Retired” is archived');
  const reads = sent.map((s) => `${s.method} ${s.path}`);
  expect(reads).toContain('GET /v1/records/option_list?sort=label&limit=200&offset=0');
  expect(reads).toContain('GET /v1/records/option_value?f.list_id=00000000-0000-4000-8000-0000000b0001&sort=sort_order&limit=200&offset=0');
  expect(sent.every((s) => s.tenant === T1), 'lists: every read names the agency').toBe(true);
});

test('a server that answers fewer rows than asked is read page after page, up to its total', async ({ page }) => {
  const sent = await server(page, false, 2);
  await open(page, LIVE, LISTS, 1280);
  await expect(page.locator('tbody tr')).toHaveCount(5);
  expect(await order(page), 'lists: every page is read').toEqual(['employed', 'teacher', 'student', 'job_seeker', 'retired']);
  await expect(page.getByRole('navigation', { name: 'Your lists' }).getByRole('button')).toHaveCount(3);
  const offsets = sent.filter((s) => s.path.startsWith('/v1/records/option_value')).map((s) => new URL(s.path, 'http://x').searchParams.get('offset'));
  expect(offsets).toEqual(['0', '2', '4']);
});

test("an agency's late answer never shows under the next agency", async ({ page }) => {
  const f = fixture();
  await page.route('**/v1/records/option_**', async (r) => {
    const north = r.request().headers()['x-tenant'] === T1;
    if (north) await new Promise((ok) => setTimeout(ok, 1200));
    const lists = r.request().url().includes('/option_list?');
    const items = lists ? [{ ...f.lists[0], label: north ? 'NorthList' : 'SouthList' }] : north ? [] : f.values.slice(0, 5);
    return r.fulfill({ json: { items, total: items.length, can: { create: true } } });
  });
  await open(page, LIVE, LISTS, 1280);
  await page.evaluate((h) => (location.hash = h), `#/agency/${T2}/lists`);
  await expect(page.getByRole('heading', { name: 'SouthList', level: 2 })).toBeVisible();
  await page.waitForTimeout(1500);
  await expect(page.getByRole('heading', { name: 'SouthList', level: 2 }), 'lists: a late answer stays with its agency').toBeVisible();
});

test('the French console names the lists and values in French', async ({ page }) => {
  await open(page, FIXTURES, LISTS, 1280, '?locale=fr');
  await expect(page.getByRole('heading', { name: 'Listes partagées', level: 1 })).toBeVisible();
  await expect(page.getByRole('navigation', { name: 'Vos listes' }).getByRole('button').first()).toHaveText('Situation professionnelle');
  await expect(row(page, 'employed')).toContainText('Salarié');
});

for (const w of WIDTHS)
  test(`the Shared lists page fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, LISTS, w);
    await expect(row(page, 'employed')).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
