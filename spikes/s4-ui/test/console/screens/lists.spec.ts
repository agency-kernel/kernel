import { readFileSync } from 'node:fs';
import { expect, test, type Page, type Route } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// Shared lists (bo-option-lists, board F4, a tab of Forms): the agency's lists of choices, over the option_list and
// option_value records. Add, rename, order, archive and bring back; saved at once; read-only for anyone the server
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
 * `late`: what a request waits for, a write before it is made, a read once its rows are taken.
 */
function server(page: Page, reader = false, cap = 200, delay = 0, shape?: (f: ReturnType<typeof fixture>) => void, late?: (method: string, url: URL) => Promise<void> | undefined) {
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
    if (req.method() === 'POST' && !url.pathname.split('/')[5] && url.pathname.split('/').length === 4) {
      const made = { ...body, id: `00000000-0000-4000-8000-0000000d000${f.values.length % 10}`, status: 'active', version: 1 };
      f.values.push(made);
      return r.fulfill({ status: 201, json: made });
    }
    if (req.method() !== 'GET') {
      await late?.(req.method(), url);
      const target = f.values.find((x: { id: string }) => x.id === url.pathname.split('/')[4]);
      if (req.method() === 'PATCH' && target?.status !== 'active') return r.fulfill({ status: 409, json: { code: 'lifecycle.read_only' } });
      // the server's answer: the record as it now is, at its next version (a command sets the lifecycle state)
      const id = url.pathname.split('/')[4];
      const v = f.values.find((x: { id: string }) => x.id === id);
      const cmd = url.pathname.split('/')[5];
      Object.assign(v, cmd ? { status: cmd === 'archive' ? 'archived' : 'active' } : body, { version: v.version + 1 });
      // a command answers {dry_run, record, replayed} (run_command), a PATCH the record itself
      return r.fulfill({ json: cmd ? { dry_run: false, record: v, replayed: false } : v });
    }
    if (url.pathname.endsWith('/option_list')) return r.fulfill({ json: { ...paged(url, f.lists.map((l: object) => ({ ...l, _can: can }))), can: { create: !reader } } });
    const list = url.searchParams.get('f.list_id');
    const items = f.values.filter((v: { list_id: string }) => v.list_id === list).sort((a: { sort_order: number }, b: { sort_order: number }) => a.sort_order - b.sort_order).map((v: { status: string }) => ({ ...v, _can: { ...can, archive: !reader && v.status === 'active', reactivate: !reader && v.status === 'archived' } }));
    const answer = paged(url, items);
    await late?.('GET', url);
    return r.fulfill({ json: { ...answer, can: { create: !reader } } });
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
  expect(reads).toContain('GET /v1/records/option_list?sort=label&limit=25&offset=0');
  expect(reads).toContain('GET /v1/records/option_value?f.list_id=00000000-0000-4000-8000-0000000b0001&sort=sort_order&limit=25&offset=0');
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
  await expect(row(page, 'employed').getByRole('button', { name: 'Move Employed down' })).toBeDisabled();
  await expect(page.getByRole('form', { name: 'Add a value' })).toHaveCount(0);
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

test('a move swaps two order numbers and a new value goes last', async ({ page }) => {
  const sent = await server(page);
  await open(page, LIVE, LISTS, 1280);
  const writes = () => sent.filter((s) => s.method !== 'GET').map(({ method, path, body }) => ({ method, path, body }));
  await row(page, 'student').getByRole('button', { name: 'Move Student up' }).click();
  await expect.poll(writes).toEqual([
    { method: 'PATCH', path: '/v1/records/option_value/00000000-0000-4000-8000-0000000c0003', body: { sort_order: 20, version: 1 } },
    { method: 'PATCH', path: '/v1/records/option_value/00000000-0000-4000-8000-0000000c0002', body: { sort_order: 30, version: 1 } },
  ]);
  await expect.poll(() => order(page)).toEqual(['employed', 'student', 'teacher', 'job_seeker', 'retired']);
  await page.getByLabel('New value, in English').fill('Volunteer');
  await page.getByRole('form', { name: 'Add a value' }).getByLabel('In French').fill('Bénévole');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await expect.poll(() => writes()[2]).toEqual({
    method: 'POST',
    path: '/v1/records/option_value',
    body: { list_id: '00000000-0000-4000-8000-0000000b0001', code: 'volunteer', label: 'Volunteer', labels: { fr: 'Bénévole' }, sort_order: 60 },
  });
});

test('a move passes over an archived value, which is never written', async ({ page }) => {
  const sent = await server(page);
  await open(page, LIVE, LISTS, 1280);
  // job_seeker 40, retired 50 (archived): job_seeker has no active value below it
  await expect(row(page, 'job_seeker').getByRole('button', { name: 'Move Looking for work down' }), 'lists: a move writes active values only').toBeDisabled();
  await row(page, 'teacher').getByRole('button', { name: 'Archive' }).click();
  await expect(row(page, 'teacher').getByRole('button', { name: 'Bring back' })).toBeVisible();
  await row(page, 'student').getByRole('button', { name: 'Move Student up' }).click();
  const patches = () => sent.filter((s) => s.method === 'PATCH').map((s) => [s.path.split('/').pop(), s.body]);
  await expect.poll(patches, { message: 'lists: a move writes active values only' }).toEqual([
    ['00000000-0000-4000-8000-0000000c0003', { sort_order: 10, version: 1 }],
    ['00000000-0000-4000-8000-0000000c0001', { sort_order: 30, version: 1 }],
  ]);
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect.poll(() => order(page)).toEqual(['student', 'teacher', 'employed', 'job_seeker', 'retired']);
});

test('in the fixtures build a new value and its place are kept', async ({ page }) => {
  await open(page, FIXTURES, LISTS, 1280);
  await page.getByRole('navigation', { name: 'Your lists' }).getByRole('button', { name: 'Session type' }).click();
  await page.getByLabel('New value, in English').fill('Bike');
  await page.getByRole('form', { name: 'Add a value' }).getByLabel('In French').fill('Vélo');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await row(page, 'bike').getByRole('button', { name: 'Move Bike up' }).click();
  await expect.poll(() => order(page)).toEqual(['in_person', 'bike', 'remote']);
  const vals = (await stored(page)).values.filter((v: { list_id: string }) => v.list_id.endsWith('03')).sort((a: { sort_order: number }, b: { sort_order: number }) => a.sort_order - b.sort_order);
  expect(vals.map((v: { code: string; labels?: { fr?: string } }) => [v.code, v.labels?.fr])).toEqual([['in_person', 'En présentiel'], ['bike', 'Vélo'], ['remote', 'À distance']]);
});

test('values with equal numbers are put in order on a move', async ({ page }) => {
  const sent = await server(page, false, 200, 0, (f) => f.values.forEach((v: { sort_order: number }) => (v.sort_order = 0)));
  await open(page, LIVE, LISTS, 1280);
  await row(page, 'student').getByRole('button', { name: 'Move Student up' }).click();
  await expect.poll(() => order(page), { message: 'lists: equal numbers are put in order' }).toEqual(['retired', 'employed', 'student', 'teacher', 'job_seeker']);
  const moved = sent.filter((s) => s.method === 'PATCH').map((s) => [s.path.split('/').pop()!.slice(-2), (s.body as { sort_order: number }).sort_order]);
  expect(moved).toEqual([['01', 10], ['03', 20], ['02', 30], ['04', 40]]);
});

test('a press on a move right after typing is kept, and quick adds each go last', async ({ page }) => {
  const sent = await server(page, false, 200, 300);
  await open(page, LIVE, LISTS, 1280);
  await row(page, 'teacher').getByLabel('English name of Teacher').fill('Trainer');
  await row(page, 'student').getByRole('button', { name: 'Move Student up' }).hover();
  await page.mouse.down();
  await page.waitForTimeout(80);
  await page.mouse.up();
  const patches = () => sent.filter((s) => s.method === 'PATCH').map((s) => [s.path.split('/').pop()!.slice(-2), s.body]);
  await expect.poll(patches, { message: 'lists: a press after typing is not lost' }).toEqual([
    ['02', { label: 'Trainer', version: 1 }],
    ['03', { sort_order: 20, version: 1 }],
    ['02', { sort_order: 30, version: 2 }],
  ]);
  await expect.poll(() => order(page)).toEqual(['employed', 'student', 'teacher', 'job_seeker', 'retired']);
  for (const name of ['Bus', 'Bike', 'Car']) {
    await page.getByLabel('New value, in English').fill(name);
    await page.getByRole('button', { name: 'Add', exact: true }).click();
  }
  const added = () => sent.filter((s) => s.method === 'POST' && !s.path.includes('commands')).map((s) => (s.body as { sort_order: number }).sort_order);
  await expect.poll(added, { message: 'lists: each new value goes last' }).toEqual([60, 70, 80]);
  await expect.poll(() => order(page)).toEqual(['employed', 'student', 'teacher', 'job_seeker', 'retired', 'bus', 'bike', 'car']);
});

test('a name with no letter or digit is refused with a word, and a long code stays within 40 characters', async ({ page }) => {
  const sent = await server(page);
  await open(page, LIVE, LISTS, 1280);
  await page.getByLabel('New value, in English').fill('…');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(page.getByRole('form', { name: 'Add a value' }).getByRole('alert')).toBeVisible();
  const long = 'Looking for work in a school or a library';
  for (let n = 0; n < 2; n++) {
    await page.getByLabel('New value, in English').fill(long);
    await page.getByRole('button', { name: 'Add', exact: true }).click();
    await expect(page.getByLabel('New value, in English')).toHaveValue('');
  }
  const codes = () => sent.filter((s) => s.method === 'POST').map((s) => (s.body as { code: string }).code);
  await expect.poll(codes).toEqual(['looking_for_work_in_a_school_or_a_librar', 'looking_for_work_in_a_school_or_a_libr_2']);
});

test('a move made just after an archive passes over the archived value, with no false message', async ({ page }) => {
  const sent = await server(page, false, 200, 100);
  await open(page, LIVE, LISTS, 1280);
  await row(page, 'teacher').getByRole('button', { name: 'Archive' }).click();
  await row(page, 'student').getByRole('button', { name: 'Move Student up' }).click();
  const patches = () => sent.filter((s) => s.method === 'PATCH').map((s) => [s.path.split('/').pop()!.slice(-2), s.body]);
  await expect.poll(patches, { message: 'lists: a command is read as its record' }).toEqual([
    ['03', { sort_order: 10, version: 1 }],
    ['01', { sort_order: 30, version: 1 }],
  ]);
  await expect.poll(() => order(page)).toEqual(['student', 'teacher', 'employed', 'job_seeker', 'retired']);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a refused add keeps the name typed', async ({ page }) => {
  await server(page);
  await page.route('**/v1/records/option_value', (r) => (r.request().method() === 'POST' ? r.fulfill({ status: 422, json: { code: 'field.invalid' } }) : r.fallback()));
  await open(page, LIVE, LISTS, 1280);
  await page.getByLabel('New value, in English').fill('Bus');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(page.getByRole('alert')).toBeVisible();
  await expect(page.getByLabel('New value, in English')).toHaveValue('Bus');
});

test('a double press on Add makes the value once', async ({ page }) => {
  const sent = await server(page, false, 200, 400);
  await open(page, LIVE, LISTS, 1280);
  await page.getByLabel('New value, in English').fill('Tram');
  await page.getByRole('button', { name: 'Add', exact: true }).dblclick();
  await page.getByLabel('New value, in English').press('Enter');
  await expect(row(page, 'tram')).toBeVisible();
  const posts = sent.filter((s) => s.method === 'POST').map((s) => (s.body as { code: string }).code);
  expect(posts, 'lists: a double press makes one value').toEqual(['tram']);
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

// ds-paging-web: a long list is read and shown a page at a time.
const long = (n: number) => (f: ReturnType<typeof fixture>) => {
  const v = f.values.find((x: { code: string }) => x.code === 'employed');
  f.values = Array.from({ length: n }, (_, i) => ({ ...v, id: `00000000-0000-4000-8000-0000001${String(i).padStart(5, '0')}`, code: `v${i + 1}`, label: `Value ${i + 1}`, labels: null, sort_order: (i + 1) * 10 }));
  f.lists = Array.from({ length: 30 }, (_, i) => ({ ...f.lists[0], id: i ? `00000000-0000-4000-8000-0000002${String(i).padStart(5, '0')}` : f.lists[0].id, code: `l${i + 1}`, label: `List ${i + 1}`, labels: null }));
};
test('long lists are read a page at a time, each value once, and the open list stays open', async ({ page }) => {
  const sent = await server(page, false, 200, 0, long(60));
  await open(page, LIVE, LISTS, 1280);
  const pages = page.getByRole('navigation', { name: 'Pages of List 1' });
  await expect(page.locator('tbody tr')).toHaveCount(25);
  expect(sent.filter((s) => s.path.includes('option_value')).every((s) => s.path.includes('limit=25&offset=0')), 'lists: ONLY THE PAGE SHOWN IS READ').toBe(true);
  const seen = await order(page);
  await pages.getByRole('button', { name: 'Page 2' }).click();
  await expect(row(page, 'v26')).toBeVisible();
  seen.push(...(await order(page)));
  // to the end by keyboard; the focus stays on Next
  const next = pages.getByRole('button', { name: 'Next page' });
  await next.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: 'of 60' })).toHaveText('51–60 of 60');
  await expect(row(page, 'v51')).toBeVisible();
  await expect(next, 'lists: THE LAST PAGE KEEPS THE FOCUS').toBeFocused();
  seen.push(...(await order(page)));
  expect(new Set(seen).size, 'lists: NO VALUE TWICE OR LOST').toBe(60);
  await page.getByRole('navigation', { name: 'Pages of Your lists' }).getByRole('button', { name: 'Page 2' }).click();
  await expect(page.getByRole('button', { name: 'List 26' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'List 1', level: 2 }), 'lists: THE OPEN LIST STAYS').toBeVisible();
  expect(await noSidewaysScroll(page)).toBe(true);
});

test('a move across the edge of a page and a new value are followed to their page', async ({ page }) => {
  const sent = await server(page, false, 200, 0, long(30));
  await open(page, LIVE, LISTS, 1280);
  await expect(row(page, 'v1').getByRole('button', { name: 'Move Value 1 up' })).toBeDisabled();
  await row(page, 'v25').getByRole('button', { name: 'Move Value 25 down' }).click();
  await expect(row(page, 'v25'), 'lists: A MOVE GOES ON TO THE NEXT PAGE').toBeVisible();
  await expect.poll(() => order(page)).toEqual(['v25', 'v27', 'v28', 'v29', 'v30']);
  await expect(row(page, 'v25').getByRole('button', { name: 'Move Value 25 down' }), 'lists: THE KEYBOARD GOES ON FROM THE ROW, SAME ARROW').toBeFocused();
  expect(sent.filter((s) => s.method === 'PATCH').map((s) => s.body)).toEqual([{ sort_order: 260, version: 1 }, { sort_order: 250, version: 1 }]);
  await expect(row(page, 'v30').getByRole('button', { name: 'Move Value 30 down' })).toBeDisabled();
  await page.getByRole('navigation', { name: 'Pages of List 1' }).getByRole('button', { name: 'Page 1' }).click();
  await expect(row(page, 'v26')).toBeVisible();
  await page.getByLabel('New value, in English').fill('Value 30');
  await page.getByRole('button', { name: 'Add', exact: true }).click();
  await expect.poll(() => order(page), { message: 'lists: A NEW VALUE IS LAST, ON ITS PAGE' }).toEqual(['v25', 'v27', 'v28', 'v29', 'v30', 'value_30']);
  expect(sent.findLast((s) => s.method === 'POST')?.body).toMatchObject({ code: 'value_30', sort_order: 310 });
});

test('a change on another page made while one is being saved is saved too', async ({ page }) => {
  const sent = await server(page, false, 200, 300, long(60));
  // the first save takes longer than reading the next page
  await page.route('**/v1/records/option_value/*000100000', async (r) => (await new Promise((ok) => setTimeout(ok, 2500)), r.fallback()));
  await open(page, LIVE, LISTS, 1280);
  const pages = page.getByRole('navigation', { name: 'Pages of List 1' });
  await expect(row(page, 'v1')).toBeVisible();
  await row(page, 'v1').getByLabel('English name of Value 1', { exact: true }).fill('One renamed');
  await pages.getByRole('button', { name: 'Page 2' }).click();
  await row(page, 'v26').getByLabel('English name of Value 26').fill('Twenty-six renamed');
  await page.keyboard.press('Tab');
  await expect.poll(() => sent.filter((s) => s.method === 'PATCH').map((s) => (s.body as { label?: string }).label).filter(Boolean), { message: 'lists: NO CHANGE IS DROPPED WHILE ANOTHER IS SAVED', timeout: 10_000 }).toEqual(['One renamed', 'Twenty-six renamed']);
  // a move that ends after the reader went on leaves them there, with the keyboard where it was
  await expect(row(page, 'v26').getByLabel('English name of Twenty-six renamed')).toBeVisible();
  await pages.getByRole('button', { name: 'Page 1' }).click();
  await row(page, 'v25').getByRole('button', { name: 'Move Value 25 down' }).click();
  await pages.getByRole('button', { name: 'Page 3' }).click();
  await expect.poll(() => sent.filter((s) => s.method === 'PATCH').length, { timeout: 10_000 }).toBe(4);
  await expect(row(page, 'v51'), 'lists: THE READER STAYS WHERE THEY WENT').toBeVisible();
  await pages.getByRole('button', { name: 'Page 2' }).click();
  await expect(row(page, 'v25')).toBeVisible();
  await expect(pages.getByRole('button', { name: 'Page 2' }), 'lists: A LATE MOVE TAKES NO FOCUS').toBeFocused();
});

test('a move that cannot read the whole list says so and writes nothing', async ({ page }) => {
  const sent = await server(page, false, 200, 0, long(60));
  await open(page, LIVE, LISTS, 1280);
  await expect(row(page, 'v25')).toBeVisible();
  await page.route('**/v1/records/option_value?*limit=200*', (r) => r.fulfill({ status: 503, json: { code: 'internal.error' } }));
  await row(page, 'v10').getByRole('button', { name: 'Move Value 10 down' }).click();
  await expect(page.getByRole('alert')).toBeVisible();
  expect(sent.filter((s) => s.method !== 'GET'), 'lists: NOTHING IS WRITTEN FROM HALF A LIST').toEqual([]);
});

test('an older answer that comes late never replaces what a save left: the next change goes at the newer version', async ({ page }) => {
  /** Held until opened: the save of value 1, that of value 26, and page 1 as read the second time. */
  const gate = () => {
    let open = () => {};
    return { until: new Promise<void>((ok) => (open = ok)), open: () => open(), reached: false };
  };
  const [first, other, read] = [gate(), gate(), gate()];
  let [writes, reads] = [0, 0];
  const sent = await server(page, false, 200, 0, long(60), (method, url) => {
    const g = method === 'PATCH' ? [first, other][writes++] : url.pathname.endsWith('/option_value') && url.searchParams.get('offset') === '0' && ++reads === 2 ? read : undefined;
    if (g) g.reached = true;
    return g?.until;
  });
  await open(page, LIVE, LISTS, 1280);
  const pages = page.getByRole('navigation', { name: 'Pages of List 1' });
  await row(page, 'v1').getByLabel('English name of Value 1', { exact: true }).fill('One renamed');
  await pages.getByRole('button', { name: 'Page 2' }).click();
  await row(page, 'v26').getByLabel('English name of Value 26').fill('Twenty-six renamed');
  await pages.getByRole('button', { name: 'Page 1' }).click();
  await expect.poll(() => read.reached, { message: 'page 1 is read while value 1 is still being saved' }).toBe(true);
  first.open();
  await expect.poll(() => other.reached, { message: 'value 1 is saved, value 26 is being saved' }).toBe(true);
  read.open();
  await row(page, 'v1').getByLabel('English name of Value 1', { exact: true }).fill('One again');
  await page.keyboard.press('Tab');
  other.open();
  const patches = () => sent.filter((s) => s.method === 'PATCH').map((s) => s.body);
  await expect.poll(() => patches().length).toBe(3);
  expect(patches()[2], 'lists: AN OLDER ANSWER NEVER REPLACES A NEWER ONE').toEqual({ label: 'One again', version: 2 });
});
