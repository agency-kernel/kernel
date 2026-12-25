import { readFileSync } from 'node:fs';
import { expect, test, type Page, type Route } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// Shared lists (bo-option-lists, board F4, a tab of Forms): the agency's lists of choices, over the option_list and
// option_value records. Rename per language, archive and bring back; saved at once; read-only for anyone the server
// does not let write.
const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const LISTS = `#/agency/${T1}/lists`;
const fixture = () =>
  JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/option-lists.json', import.meta.url), 'utf8'));
const row = (page: Page, code: string) => page.locator(`tr[data-value="${code}"]`);
const stored = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.lists.${T1}`);
const order = (page: Page) => page.locator('tbody tr').evaluateAll((rs) => rs.map((r) => r.getAttribute('data-value')));

/**
 * A server over the fixture: what the page sends, and the answers of the records edge (manager unless `reader`). It
 * pages as the server does: at most `cap` rows per answer whatever `limit` asks, from `offset`, with the `total`.
 */
function server(page: Page, reader = false, cap = 200, delay = 0, shape?: (f: ReturnType<typeof fixture>) => void) {
  const f = fixture();
  shape?.(f);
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
    if (delay) await new Promise((ok) => setTimeout(ok, delay));
    if (reader && req.method() !== 'GET') return r.fulfill({ status: 403, json: { code: 'access.denied' } });
    if (req.method() !== 'GET') {
      // the server's answer: the record as it now is, at its next version (a command sets the lifecycle state)
      const id = url.pathname.split('/')[4];
      const v = f.values.find((x: { id: string }) => x.id === id);
      const cmd = url.pathname.split('/')[5];
      Object.assign(v, cmd ? { status: cmd === 'archive' ? 'archived' : 'active' } : body, { version: v.version + 1 });
      return r.fulfill({ json: v });
    }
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
  await expect(row(page, 'employed').getByLabel('French name of Employed')).toHaveValue('Salarié');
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

test('the product build sends a rename and an archive to the records edge', async ({ page }) => {
  const sent = await server(page);
  await open(page, LIVE, LISTS, 1280);
  const writes = () => sent.filter((s) => s.method !== 'GET').map(({ method, path, body }) => ({ method, path, body }));
  await row(page, 'teacher').getByLabel('French name of Teacher').fill('Professeur');
  await row(page, 'teacher').getByLabel('French name of Teacher').blur();
  await expect.poll(writes, { message: 'lists rename: PATCH at the version read' }).toEqual([{ method: 'PATCH', path: '/v1/records/option_value/00000000-0000-4000-8000-0000000c0002', body: { labels: { fr: 'Professeur' }, version: 1 } }]);
  await row(page, 'employed').getByRole('button', { name: 'Archive' }).click();
  await expect.poll(() => writes()[1]).toEqual({ method: 'POST', path: '/v1/commands/option_values/00000000-0000-4000-8000-0000000c0001/archive', body: {} });
});

test('someone the server does not let write reads the lists and is offered no change', async ({ page }) => {
  await server(page, true);
  await open(page, LIVE, LISTS, 1280);
  await expect(page.getByTestId('lists-read-only')).toBeVisible();
  await expect(row(page, 'employed').getByLabel('English name of Employed'), 'lists reader: the values are read-only').toHaveAttribute('readonly', '');
  await expect(page.getByRole('button', { name: 'Archive' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Bring back' })).toHaveCount(0);
});

test('a refused or stale change says so, and the page shows what the server holds', async ({ page }) => {
  await server(page);
  await page.route('**/v1/records/option_value/*', (r) => r.fulfill({ status: 409, json: { code: 'record.stale' } }));
  await open(page, LIVE, LISTS, 1280);
  await row(page, 'student').getByLabel('English name of Student').fill('Pupil');
  await row(page, 'student').getByLabel('English name of Student').blur();
  await expect(page.getByRole('alert')).toHaveText('Someone changed this list meanwhile. The page now shows their change: make yours again.');
  await expect(row(page, 'student').getByLabel('English name of Student')).toHaveValue('Student');
});

test('in the fixtures build a rename and an archive are kept, and a code never follows a rename', async ({ page }) => {
  await open(page, FIXTURES, LISTS, 1280);
  await row(page, 'student').getByLabel('English name of Student').fill('Pupil');
  await row(page, 'student').getByLabel('English name of Student').blur();
  await expect(row(page, 'student').getByLabel('English name of Pupil')).toHaveValue('Pupil');
  await row(page, 'student').getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByTestId('archived-note')).toContainText('“Pupil”, “Retired” are archived');
  await row(page, 'student').getByRole('button', { name: 'Bring back' }).click();
  await expect(page.getByTestId('archived-note')).toContainText('“Retired” is archived');
  const v = (await stored(page)).values.find((x: { code: string }) => x.code === 'student');
  expect([v.code, v.label, v.status]).toEqual(['student', 'Pupil', 'active']);
});

test('a French name typed while the English one is being saved is kept and sent at the next version', async ({ page }) => {
  const sent = await server(page, false, 200, 300);
  await open(page, LIVE, LISTS, 1280);
  const english = row(page, 'teacher').getByLabel('English name of Teacher');
  await english.fill('Trainer');
  await english.press('Tab');
  await page.keyboard.type('Formateur');
  await page.keyboard.press('Tab');
  const patches = () => sent.filter((s) => s.method === 'PATCH').map((s) => s.body);
  await expect.poll(patches, { message: 'lists: one write after the other, each at the version the last one left' }).toEqual([
    { label: 'Trainer', version: 1 },
    { labels: { fr: 'Formateur' }, version: 2 },
  ]);
  await expect(row(page, 'teacher').getByLabel('French name of Trainer')).toHaveValue('Formateur');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('text typed while a save is read again is kept whole, and an undo is sent', async ({ page }) => {
  const sent = await server(page, false, 200, 300);
  await open(page, LIVE, LISTS, 1280);
  const english = row(page, 'teacher').locator('input').first();
  await english.fill('First');
  await english.press('Tab');
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('End');
  await page.keyboard.type(' and longer name', { delay: 50 });
  await page.keyboard.press('Tab');
  const labels = () => sent.filter((s) => s.method === 'PATCH' && (s.body as { label?: string }).label).map((s) => s.body);
  await expect.poll(labels, { message: 'lists: text being typed is never overwritten' }).toEqual([
    { label: 'First', version: 1 },
    { label: 'First and longer name', version: 2 },
  ]);
  const student = row(page, 'student').locator('input').first();
  await student.fill('Oops');
  await student.press('Tab');
  await student.fill('Student');
  await student.press('Tab');
  await expect.poll(() => labels().slice(2), { message: 'lists: an undo is sent' }).toEqual([
    { label: 'Oops', version: 1 },
    { label: 'Student', version: 2 },
  ]);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a refusal stays said when another change succeeds after it', async ({ page }) => {
  await server(page, false, 200, 150);
  await page.route('**/v1/records/option_value/00000000-0000-4000-8000-0000000c0003', async (r) => {
    if (r.request().method() !== 'PATCH') return r.fallback();
    await new Promise((ok) => setTimeout(ok, 300));
    return r.fulfill({ status: 409, json: { code: 'record.stale' } });
  });
  await open(page, LIVE, LISTS, 1280);
  await row(page, 'student').getByLabel('English name of Student').fill('Pupil');
  await row(page, 'student').getByLabel('English name of Student').blur();
  await row(page, 'employed').getByRole('button', { name: 'Archive' }).click();
  await expect(row(page, 'employed').getByRole('button', { name: 'Bring back' })).toBeVisible();
  await page.waitForTimeout(400);
  await expect(page.getByRole('alert'), 'lists: a refusal stays said').toHaveText('Someone changed this list meanwhile. The page now shows their change: make yours again.');
});

test("a colleague's rename of both names follows into untouched fields and is never undone", async ({ page }) => {
  let f: { values: { code: string; label: string; labels?: Record<string, string>; version: number }[] } | undefined;
  const sent = await server(page, false, 200, 0, (x) => (f = x));
  await open(page, LIVE, LISTS, 1280);
  await expect(row(page, 'teacher').getByLabel('French name of Teacher')).toHaveValue('Enseignant');
  const t = f!.values.find((v) => v.code === 'teacher')!;
  Object.assign(t, { label: 'Trainer', labels: { ...t.labels, fr: 'Formateur' }, version: t.version + 1 });
  await row(page, 'employed').getByRole('button', { name: 'Archive' }).click(); // the list is read again
  const en = row(page, 'teacher').locator('input').first();
  await expect(en).toHaveValue('Trainer');
  await expect(row(page, 'teacher').locator('input').nth(1), "lists: a colleague's rename is never undone").toHaveValue('Formateur');
  await en.focus();
  for (const k of ['Tab', 'Tab']) await page.keyboard.press(k);
  await page.waitForTimeout(300);
  expect(sent.filter((s) => s.method === 'PATCH'), "lists: a colleague's rename is never undone").toEqual([]);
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
  await expect(row(page, 'employed').getByLabel('Nom français de Employed')).toHaveValue('Salarié');
});

for (const w of WIDTHS)
  test(`the Shared lists page fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, LISTS, w);
    await expect(row(page, 'employed')).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });
