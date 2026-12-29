// ds-paging-phone: a phone's list, native and phone web (one renderer): it reads on as the reader nears its end, draws
// only the rows near the screen, says where it ends, offers a retry when a page fails, is read again by a pull, and is
// where it was left on the way back from a record. The learners page over mocked learners; the records API here pages
// by offset, as the server does.
import { test, expect, devices, type Locator, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE } from './util';

test.describe.configure({ mode: 'parallel' });
const { viewport, userAgent, hasTouch, isMobile } = devices['Pixel 7'];
test.use({ viewport, userAgent, hasTouch, isMobile });

const TENANT = 'oakridge-tutoring';
const PAGING = { size: 25, sizes: [10, 25, 50, 100], max: 200 };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const learner = (n: number) => ({ id: `l-${String(n).padStart(4, '0')}`, last_name: `Learner ${String(n).padStart(4, '0')}`, first_name: 'Sam', level: n % 2 ? 'middle' : 'primary', mode: 'remote', status: n % 3 ? 'active' : 'archived', created_at: '2026-09-01', _can: {} });

const metaOf = (entity: string, paging: typeof PAGING) => {
  const m: any = meta(entity);
  return { ...m, paging, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } };
};

/** `slow`: the processor that many times slower, a modest phone: what a late measure or a late block breaks shows. */
type Opts = { slow?: number; total?: number; paging?: typeof PAGING; props?: Record<string, unknown>; /** Blocks put before the list, and under it. */ over?: object[]; under?: object[]; /** Blocks put first on the page of groups. */ elsewhere?: object[] };
async function open(page: Page, { slow = 1, total = 260, paging = PAGING, props = {}, over = [], under = [], elsewhere = [] }: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      Object.assign(n.props, { collapse: undefined, search: {}, filters: [{ field: 'status', label: 'Status' }], ...props });
      if (!('page_size' in props)) delete n.props.page_size;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  const layout = files.pages['page.learners'].layout;
  visit(layout);
  const at = layout.children.findIndex((n: any) => n.id === 'list');
  layout.children.splice(at, 1, ...over, layout.children[at], ...under);
  files.pages['page.cohorts'].layout.children.unshift(...elsewhere);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const phone = core.clients.find((c) => c.id === 'native-1.4')!;
  const client = { ...phone, blocks: [...phone.blocks, 'filter-panel@1'] } as typeof phone;
  await page.route('**/clients.json', (route) => json(route, 200, [client]));
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/native-1.4/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  if (slow > 1) await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: slow });
  const server = { rows: Array.from({ length: total }, (_, i) => learner(i + 1)), reads: [] as URLSearchParams[], down: false, refused: false, /** Reads it answers only once released. */ held: null as null | { of: (p: URLSearchParams) => boolean; until: Promise<void> } };
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, metaOf(entity, paging)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && id) return json(route, 200, { ...server.rows.find((r) => r.id === id), version: 1 });
    if (kind === 'records' && entity === 'learner') {
      const p = u.searchParams;
      server.reads.push(p);
      if (server.down) return route.abort();
      if (server.refused) return json(route, 403, { code: 'access.query_denied', params: { query: 'learner' } });
      if (server.held?.of(p)) await server.held.until;
      const levels: string[] | undefined = JSON.parse(p.get('filter') ?? 'null')?.values;
      const got = server.rows.filter((r) => (!p.get('q') || r.last_name.includes(p.get('q')!)) && (!p.get('f.status') || r.status === p.get('f.status')) && (!levels || levels.includes(r.level)));
      if (p.get('sort') === '-last_name') got.reverse();
      const offset = Number(p.get('offset') ?? 0);
      return json(route, 200, { items: got.slice(offset, offset + Math.min(Number(p.get('limit') ?? 25), paging.max)), total: got.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=native-1.4&locale=en#/page.learners`);
  const list = page.getByTestId('node-list');
  await expect(list.locator('[data-testid^="row-"]').first()).toBeVisible();
  return { server, list, rows: list.locator('[data-testid^="row-"]'), end: page.getByTestId('list-end') };
}
const drawn = (page: Page) => page.locator('[data-testid^="row-l-"]').evaluateAll((els) => els.map((e) => e.getAttribute('data-testid')!.slice(4)));
/** The first row on the screen and how far its top is from the screen's. */
const first = (page: Page) =>
  page.evaluate(() => {
    const el = [...document.querySelectorAll('[data-testid^="row-l-"]')].find((e) => e.getBoundingClientRect().bottom > 0);
    if (!el) return { id: '', top: 0 };
    return { id: el.getAttribute('data-testid')!.slice(4), top: Math.round(el.getBoundingClientRect().top) };
  });
/** On the screen, not only drawn below it. */
const onScreen = (l: Locator) => l.evaluateAll((els) => els.some((e) => e.getBoundingClientRect().top < innerHeight));
/** Scrolls as a finger does, by `dy` a step, until `done`; every row seen on the way, in order. */
async function scroll(page: Page, done: () => Promise<boolean>, dy = 700): Promise<string[]> {
  const seen: string[] = [];
  await page.mouse.move(200, 500);
  for (let i = 0; i < 400; i++) {
    for (const id of await drawn(page)) if (!seen.includes(id)) seen.push(id);
    if (await done()) return seen;
    await page.mouse.wheel(0, dy);
    await page.waitForTimeout(30);
  }
  throw new Error(`never done scrolling; ${seen.length} rows seen`);
}
const numbered = (n: number) => Array.from({ length: n }, (_, i) => learner(i + 1).id);

test('phone list: a short list is whole, says so, and has no pager', async ({ page }) => {
  const { rows, end, list } = await open(page, { total: 8 });
  await expect(rows).toHaveCount(8);
  await expect(end).toHaveText('End of the list, 8 shown');
  await expect(list.getByRole('navigation', { name: 'Pages' }), 'A PHONE LIST HAS NO PAGE BUTTONS').toHaveCount(0);
});

test('phone list: a thousand rows, each once and in order, only those near the screen drawn', async ({ page }) => {
  test.setTimeout(90_000);
  const { end, server, rows } = await open(page, { total: 1000 });
  await expect(rows.first(), 'A SCREEN READER HEARS THE WHOLE LIST\'S LENGTH').toHaveAttribute('aria-setsize', '1000');
  let most = 0;
  const seen = await scroll(page, async () => {
    most = Math.max(most, (await drawn(page)).length);
    return onScreen(end);
  });
  expect(seen, 'NO ROW TWICE, MISSING OR OUT OF ORDER').toEqual(numbered(1000));
  expect(most, 'ONLY THE ROWS NEAR THE SCREEN ARE DRAWN').toBeLessThan(70);
  await expect(end).toHaveText('End of the list, 1000 shown');
  await expect(page.getByTestId('row-l-1000'), 'A ROW SAYS ITS PLACE IN THE WHOLE LIST').toHaveAttribute('aria-posinset', '1000');
  expect(server.reads[0].get('limit'), 'THE AGENCY\'S PAGE SIZE').toBe('25');
  // smooth: no long stop of the page while a screen of rows goes by
  const slowest = await page.evaluate(async () => {
    const gaps: number[] = [];
    const page = [...document.querySelectorAll<HTMLElement>('*')].filter((e) => e.scrollHeight > e.clientHeight + 1000 && /auto|scroll/.test(getComputedStyle(e).overflowY))[0] ?? document.scrollingElement!;
    let was = performance.now();
    for (let i = 0; i < 120; i++) {
      page.scrollTop -= 60;
      await new Promise((r) => requestAnimationFrame(r));
      gaps.push(performance.now() - was);
      was = performance.now();
    }
    return gaps.sort((a, b) => a - b)[Math.floor(gaps.length * 0.9)];
  });
  expect(slowest, 'A LONG LIST SCROLLS SMOOTHLY (nine frames of ten)').toBeLessThan(50);
});

test('phone list: rows added and removed while it is read are neither lost nor shown twice', async ({ page }) => {
  const { end, server } = await open(page, { total: 120 });
  await scroll(page, async () => server.reads.length > 1);
  // the first row goes: every offset after it now points one row further
  server.rows.shift();
  await scroll(page, () => onScreen(end));
  await expect(end).toHaveText('End of the list, 119 shown');
  await page.evaluate(() => document.querySelectorAll('*').forEach((e) => (e.scrollTop = 0)));
  await expect.poll(async () => (await drawn(page))[0]).toBe('l-0002');
  expect(await scroll(page, () => onScreen(end)), 'A ROW REMOVED MEANWHILE LOSES NO OTHER').toEqual(numbered(120).slice(1));
});

test('phone list: a page that fails keeps the rows and offers a retry', async ({ page }) => {
  const { end, server } = await open(page, { total: 60 });
  server.down = true;
  const failed = page.getByTestId('list-more-failed');
  await scroll(page, () => onScreen(failed));
  await expect(failed).toHaveRole('alert');
  expect((await drawn(page)).length, 'THE ROWS READ STAY').toBeGreaterThan(0);
  const asked = server.reads.length;
  await page.mouse.wheel(0, -300);
  await page.mouse.wheel(0, 300);
  await page.waitForTimeout(300);
  expect(server.reads.length, 'A FAILED PAGE IS NOT ASKED AGAIN BY ITSELF').toBe(asked);
  server.down = false;
  await failed.getByRole('button', { name: 'Retry' }).click();
  await scroll(page, () => onScreen(end));
  await expect(end).toHaveText('End of the list, 60 shown');
});

test('phone list: back from a record, the same row is at the same place, with the search and the filter', async ({ page }) => {
  test.setTimeout(90_000);
  const { rows, list } = await open(page, { slow: 4 });
  await list.getByRole('radio', { name: 'Active' }).click();
  await list.getByRole('searchbox').fill('Learner 0');
  await expect(rows.nth(2)).toHaveAttribute('data-testid', 'row-l-0004');
  await scroll(page, async () => (await drawn(page)).includes('l-0121'));
  await page.waitForTimeout(200);
  // a row well on the screen, so the click itself moves nothing
  const at = await drawn(page);
  const target = page.getByTestId(`row-${at[at.indexOf((await first(page)).id) + 2]}`).getByRole('link');
  await target.scrollIntoViewIfNeeded();
  await page.waitForTimeout(200);
  const left = await first(page);
  await target.dispatchEvent('click'); // a mouse click scrolls the page itself, now and then
  await expect(page).toHaveURL(/id=l-/);
  await page.goBack();
  await expect(page).not.toHaveURL(/id=l-/);
  expect(Math.abs((await first(page)).top - left.top), 'A RECORD OVER THE LIST LEAVES IT IN PLACE').toBeLessThanOrEqual(2);
  // another page, the list gone with its own
  await page.evaluate(() => void (location.hash = '#/page.cohorts'));
  await expect(list).toHaveCount(0);
  await page.goBack();
  await expect(list.getByRole('searchbox')).toHaveValue('Learner 0');
  await expect(list.getByRole('radio', { name: 'Active' })).toBeChecked();
  await expect.poll(async () => (await first(page)).id, { message: 'BACK TO THE LIST: THE SAME ROW' }).toBe(left.id);
  await expect.poll(async () => Math.abs((await first(page)).top - left.top), { message: 'AT THE SAME PLACE' }).toBeLessThanOrEqual(2);
  await page.waitForTimeout(1800);
  expect((await first(page)).id, 'AND IT STAYS THERE').toBe(left.id);
  // back once more, and the person moves on at once: nothing pulls them back
  await page.evaluate(() => void (location.hash = '#/page.cohorts'));
  await expect(list).toHaveCount(0);
  await page.goBack();
  await expect.poll(async () => (await first(page)).id).toBe(left.id);
  await page.mouse.wheel(0, 900);
  const past = async () => Number((await first(page)).id.slice(2)) > Number(left.id.slice(2));
  await expect.poll(past).toBe(true);
  await page.waitForTimeout(500);
  expect(await past(), 'THE READER WHO SCROLLS IS NOT PULLED BACK').toBe(true);
});

/** A finger pulls the page down, which reads its lists again. */
async function pull(page: Page) {
  await page.evaluate(() => document.querySelectorAll('*').forEach((e) => (e.scrollTop = 0)));
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', y?: number) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: y === undefined ? [] : [{ x: 200, y }] });
  await touch('touchStart', 300);
  for (let y = 320; y <= 480; y += 40) await touch('touchMove', y);
  await touch('touchEnd');
}

test('phone list: another page starts at its top', async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 240 }); // so the next page is taller than the screen too
  await open(page);
  /** How far the page is scrolled, and how far it could be. */
  const at = () => page.evaluate(() => [...document.querySelectorAll('*')].reduce(([y, max], e) => [Math.max(y, e.scrollTop), Math.max(max, e.scrollTop > 0 || e === document.scrollingElement || /auto|scroll/.test(getComputedStyle(e).overflowY) ? e.scrollHeight - e.clientHeight : 0)], [0, 0]));
  await page.mouse.move(200, 120);
  await page.mouse.wheel(0, 900);
  await expect.poll(async () => (await at())[0]).toBeGreaterThan(300);
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(page.getByTestId('node-list')).toHaveCount(0);
  await expect.poll(async () => (await at())[1], { message: 'the next page scrolls too' }).toBeGreaterThan(20);
  expect((await at())[0], 'ANOTHER PAGE STARTS AT ITS TOP').toBe(0);
});

test('phone list: a pull down reads the list again', async ({ page }) => {
  const { server, rows } = await open(page, { total: 30 });
  server.rows[0] = { ...server.rows[0], last_name: 'Changed' };
  const asked = server.reads.length;
  await pull(page);
  await expect(rows.first(), 'A PULL READS THE LIST AGAIN').toContainText('Changed');
  expect(server.reads.length).toBeGreaterThan(asked);
  await expect(page.getByTestId('page-refreshing')).toHaveCount(0);
});

test('phone list: a pull that fails keeps the rows, and Retry reads them all again; a refused one keeps none', async ({ page }) => {
  const { server, rows, end } = await open(page, { total: 8 });
  await expect(end).toBeVisible();
  server.down = true;
  server.rows[0] = { ...server.rows[0], last_name: 'Changed' };
  await pull(page);
  const failed = page.getByTestId('list-more-failed');
  await expect(failed, 'A FAILED PULL SAYS SO').toContainText('The list could not be read again.');
  await expect(rows, 'A FAILED PULL KEEPS THE ROWS').toHaveCount(8);
  server.down = false;
  await failed.getByRole('button', { name: 'Retry' }).click();
  await expect(rows.first(), 'RETRY AFTER A FAILED PULL READS THE LIST AGAIN').toContainText('Changed');
  await expect(failed).toHaveCount(0);
  server.refused = true;
  await pull(page);
  await expect(rows, 'A LIST NO LONGER ALLOWED LEAVES THE SCREEN').toHaveCount(0);
});

test('phone list: the largest page holds, and another filter starts from its first row', async ({ page }) => {
  const { server, list, rows } = await open(page, { slow: 4, total: 300, paging: { size: 10, sizes: [5, 10], max: 10 }, props: { page_size: 100 } });
  expect(new Set(server.reads.map((r) => r.get('limit'))), 'A PAGE\'S OWN SIZE NEVER PASSES THE LARGEST').toEqual(new Set(['10']));
  await scroll(page, async () => (await drawn(page)).includes('l-0060'));
  const asked = server.reads.length;
  await page.evaluate(() => document.querySelectorAll('*').forEach((e) => (e.scrollTop = 0)));
  await pull(page);
  await expect.poll(() => server.reads.length).toBeGreaterThan(asked + 4);
  expect(Math.max(...server.reads.map((r) => Number(r.get('limit')))), 'READ AGAIN WHOLE, NO READ PASSES THE LARGEST').toBe(10);
  await expect(page.getByTestId('page-refreshing')).toHaveCount(0);
  await scroll(page, async () => (await drawn(page)).includes('l-0060'));
  // chosen from deep in the list: the place in the last list is not one of the new one
  await list.getByRole('radio', { name: 'Archived' }).dispatchEvent('click');
  await expect(rows.first()).toHaveAttribute('data-testid', 'row-l-0003');
  await page.waitForTimeout(400);
  expect(Number((await first(page)).id.slice(2)), 'ANOTHER FILTER DOES NOT GO TO THE LAST ONE\'S ROW').toBe(3);
  await expect(list).toContainText('100 in all');
});

test('phone list: the agency\'s page size is the one read', async ({ page }) => {
  const { server } = await open(page, { total: 40, paging: { ...PAGING, size: 10 } });
  expect(server.reads[0].get('limit'), 'THE AGENCY\'S PAGE SIZE FROM THE FIRST READ').toBe('10');
});

const TILE = { type: 'block', id: 'under', block: 'tile@1', props: { source: 'kpis', label: 'Under the list', value: 'status__active' } };
const PANEL = (id: string, target: string) => ({ type: 'block', id, block: 'filter-panel@1', props: { targets: [target], title: 'Find learners', fields: [{ field: 'level', kind: 'chips' }] } });
/** The page of groups with a filter of its own: once one is set there, the app holds nothing of the page before. */
const ELSEWHERE = [PANEL('panel2', 'other'), { type: 'block', id: 'other', block: 'table@2', props: { query: 'q.learners.list', columns: ['last_name'] } }];
const away = (page: Page) => page.evaluate(() => void (location.hash = '#/page.cohorts'));
async function filterElsewhere(page: Page) {
  await away(page);
  await expect(page.getByTestId('node-list')).toHaveCount(0);
  await page.getByRole('button', { name: 'primary' }).click();
  await expect(page.getByRole('button', { name: 'primary' })).toHaveAttribute('aria-pressed', 'true');
  await page.goBack();
}

test('phone list: what stands under a list stays in reach, and Show more reads it on', async ({ page }) => {
  const { server, list, rows } = await open(page, { total: 300, props: { page_size: 5 }, under: [TILE] });
  const tile = page.getByText('Under the list');
  await scroll(page, () => onScreen(tile));
  await page.waitForTimeout(500);
  expect(server.reads.length, 'A LIST WITH SOMETHING UNDER IT DOES NOT READ ON BY ITSELF').toBe(1);
  expect(await onScreen(tile), 'WHAT STANDS UNDER A LIST STAYS IN REACH').toBe(true);
  await list.getByRole('button', { name: 'Show more' }).click();
  await expect(rows, 'SHOW MORE READS IT ON').toHaveCount(10);
});

test('phone list: a record opened over it, another page, and Back twice: the same row and the search', async ({ page }) => {
  const { list } = await open(page);
  await list.getByRole('searchbox').fill('Learner 0');
  await scroll(page, async () => (await drawn(page)).includes('l-0075'));
  await page.waitForTimeout(300);
  const left = await first(page);
  await page.getByTestId(`row-${left.id}`).getByRole('link').dispatchEvent('click');
  await expect(page).toHaveURL(/id=l-/);
  await away(page);
  await expect(list).toHaveCount(0);
  await page.goBack();
  await expect(page).toHaveURL(/id=l-/);
  await expect(page.getByRole('dialog'), 'the record is shown again, over its list').toBeVisible();
  await expect(list).toBeAttached();
  await page.goBack();
  await expect(page).not.toHaveURL(/id=l-/);
  await expect(list.getByRole('searchbox'), 'BACK PAST THE RECORD: THE SEARCH IS KEPT').toHaveValue('Learner 0');
  await expect.poll(async () => (await first(page)).id, { message: 'BACK PAST THE RECORD: THE SAME ROW' }).toBe(left.id);
});

test('phone list: the filter a panel set comes back with the list, to the panel too', async ({ page }) => {
  const { rows } = await open(page, { over: [PANEL('panel', 'list')], elsewhere: ELSEWHERE });
  const chip = page.getByRole('button', { name: 'middle' });
  await chip.click();
  await expect(rows.nth(1)).toHaveAttribute('data-testid', 'row-l-0003');
  await filterElsewhere(page);
  await expect(chip, 'THE PANEL SHOWS THE FILTER THAT CAME BACK').toHaveAttribute('aria-pressed', 'true');
  await expect(rows.nth(1), 'THE LIST KEEPS THE FILTER A PANEL SET').toHaveAttribute('data-testid', 'row-l-0003');
  // and it is the panel's again: taken off there, the list is whole
  await chip.click();
  await expect(rows.nth(1)).toHaveAttribute('data-testid', 'row-l-0002');
});

test('phone list: on a wide screen the sort and the cards chosen are kept too', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  const { list, rows } = await open(page, { props: { view_toggle: true }, elsewhere: ELSEWHERE });
  for (const _ of [1, 2]) await list.getByRole('columnheader', { name: /last name/i }).getByRole('button').click();
  await expect(rows.first()).toHaveAttribute('data-testid', 'row-l-0260');
  const cards = list.getByRole('group', { name: 'View' }).getByRole('button').nth(1);
  await cards.click();
  await expect(cards).toHaveAttribute('aria-pressed', 'true');
  await filterElsewhere(page);
  await expect(rows.first(), 'THE SORT IS KEPT').toHaveAttribute('data-testid', 'row-l-0260');
  await expect(cards, 'CARDS OR TABLE IS KEPT').toHaveAttribute('aria-pressed', 'true');
});

test('phone list: a search that finds the row it was at starts at its first row all the same', async ({ page }) => {
  const { list, rows } = await open(page, { props: { page_size: 100 } });
  await scroll(page, async () => Number((await first(page)).id.slice(2)) > 40);
  await page.waitForTimeout(300);
  await list.getByRole('searchbox').evaluate((e: HTMLInputElement) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(e, 'Learner 00');
    e.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await expect(list).toContainText('99 in all');
  await expect(rows.first()).toBeAttached();
  await page.waitForTimeout(600);
  expect((await first(page)).id, 'ANOTHER SEARCH STARTS AT ITS FIRST ROW').toBe('l-0001');
});

test('phone list: the answer of a filter no longer chosen changes nothing', async ({ page }) => {
  const { server, list, rows } = await open(page);
  let release = () => {};
  server.held = { of: (p) => p.get('f.status') === 'archived', until: new Promise((r) => (release = r)) };
  await list.getByRole('radio', { name: 'Archived' }).click();
  await expect.poll(() => server.reads.some((r) => r.get('f.status') === 'archived')).toBe(true);
  await list.getByRole('radio', { name: 'Active' }).click();
  await expect(rows.nth(2)).toHaveAttribute('data-testid', 'row-l-0004');
  release();
  await page.waitForTimeout(500);
  await expect(rows.nth(2), 'A LATE ANSWER CHANGES NOTHING').toHaveAttribute('data-testid', 'row-l-0004');
});

test('phone list: a place measured before another filter was chosen reads nothing for the list left behind', async ({ page }) => {
  // where a list ends is measured a moment after it is drawn: here that moment is long enough to choose a filter in
  await page.addInitScript(() => {
    const later = window.setTimeout.bind(window);
    window.setTimeout = ((f: TimerHandler, ms?: number, ...rest: unknown[]) => later(f, ms || 800, ...rest)) as typeof window.setTimeout;
  });
  const { server, list, rows } = await open(page, { total: 40, props: { page_size: 5 } });
  await list.getByRole('radio', { name: 'Archived' }).click();
  await expect.poll(() => server.reads.some((r) => r.get('f.status') === 'archived')).toBe(true);
  const from = server.reads.findIndex((r) => r.get('f.status') === 'archived');
  await page.waitForTimeout(1500);
  await expect(rows.first(), 'THE LIST CHOSEN LAST IS SHOWN').toContainText('Learner 0003');
  expect(server.reads.slice(from).filter((r) => r.get('f.status') !== 'archived').map(String), 'NOTHING IS READ FOR THE LIST LEFT BEHIND').toEqual([]);
});
