// ds-paging-web: every web list is paged with numbers, offers the page sizes the agency allows, and keeps its page, sort,
// filters and page size in the address, so Back, a reload and a link give the same place. The learners page over mocked
// learners; the records API here searches, filters, sorts (ties by id, as the server) and pages like the real one.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { DEV, WEB } from './util';

test.describe.configure({ mode: 'parallel' });

const TENANT = 'oakridge-tutoring';
const PAGING = { size: 25, sizes: [10, 25, 50, 100], max: 200 };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const learners = (n: number) =>
  Array.from({ length: n }, (_, i) => ({ id: `l-${String(i + 1).padStart(4, '0')}`, last_name: `Learner ${String(i + 1).padStart(4, '0')}`, first_name: 'Sam', level: i % 2 ? 'middle' : 'primary', mode: 'remote', status: i % 3 ? 'active' : 'paused', created_at: '2026-09-01', _can: {} }));

type Opts = { total?: number; paging?: typeof PAGING; props?: Record<string, unknown>; base?: string; to?: string; operators?: Record<string, string[]> };
async function open(page: Page, { total = 260, paging = PAGING, props = {}, base = WEB, to = 'page.learners', operators }: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      Object.assign(n.props, { collapse: undefined, search: {}, filters: [{ field: 'status', label: 'Status' }], ...props });
      if (!('page_size' in props)) delete n.props.page_size;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const rows = learners(total);
  const reads: URLSearchParams[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...(meta(entity) as any), paging, ...(entity === 'learner' && operators ? { list: { ...(meta(entity) as any).list, operators } } : {}) }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && id) return json(route, 200, { ...rows.find((r) => r.id === id), version: 1 });
    if (kind === 'records' && entity === 'learner') {
      const p = u.searchParams;
      reads.push(p);
      let got: any[] = rows.filter((r) => !p.get('q') || r.last_name.toLowerCase().includes(p.get('q')!.toLowerCase()));
      for (const [k, v] of p) if (k.startsWith('f.')) got = got.filter((r) => r[k.slice(2)] === v);
      const sort = p.get('sort') ?? '';
      const by = sort.replace(/^-/, '');
      if (by) got = [...got].sort((a, b) => (sort[0] === '-' ? -1 : 1) * String(a[by]).localeCompare(String(b[by])) || a.id.localeCompare(b.id));
      const offset = Number(p.get('offset') ?? 0);
      if (offset > 0xffffffff) return json(route, 400, { code: 'query.offset' });
      const limit = Math.min(Number(p.get('limit') ?? 25), paging.max);
      return json(route, 200, { items: got.slice(offset, offset + limit), total: got.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${to}`);
  const list = page.locator('[data-node="list"]');
  const status = list.locator('.pager').getByRole('status');
  return { reads, list, status, pages: list.getByRole('navigation', { name: 'Pages' }), size: list.getByRole('combobox', { name: 'Rows per page' }) };
}
const hash = (page: Page) => page.evaluate(() => decodeURIComponent(location.hash));
const ids = (page: Page) => page.locator('[data-node="list"] [data-row]').evaluateAll((els) => els.map((e) => e.getAttribute('data-row')!));

test('paging: one page has the range and no page buttons; an empty list only says it is empty', async ({ page }) => {
  const one = await open(page, { total: 8 });
  await expect(one.status).toHaveText('Showing 1–8 of 8');
  await expect(one.pages, 'ONE PAGE: NO PAGE BUTTONS').toHaveCount(0);
  await expect(one.size, 'fewer rows than the smallest size: no choice').toHaveCount(0);
  await one.list.getByRole('searchbox').fill('nobody');
  await expect(one.list.locator('[data-empty]')).toBeVisible();
  await expect(one.status, 'A SCREEN READER HEARS THAT NOTHING WAS FOUND').toHaveText('Showing 0–0 of 0');
  await expect(one.status).toHaveClass('visually-hidden');
});

test('paging: two pages by default, the reads the same size as the agency\'s setting, each row once', async ({ page }) => {
  const { list, status, pages, reads } = await open(page, { total: 40 });
  await expect(status).toHaveText('Showing 1–25 of 40');
  await expect(pages.locator('.page')).toHaveText(['1', '2']);
  await expect(list.getByLabel('Go to page'), 'every page has its button: no Go to').toHaveCount(0);
  const first = await ids(page);
  await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect(status).toHaveText('Showing 26–40 of 40');
  await expect(list.locator('[data-row]')).toHaveCount(15);
  const all = [...first, ...(await ids(page))];
  expect(new Set(all).size, 'NO ROW TWICE OR LOST BETWEEN PAGES').toBe(40);
  expect(new Set(reads.map((r) => r.get('limit'))), 'READ AT THE AGENCY\'S PAGE SIZE FROM THE FIRST READ').toEqual(new Set(['25']));
});

test('paging: the agency\'s page size and its largest one hold, on a page that asks for more too', async ({ page }) => {
  const paging = { size: 10, sizes: [5, 10], max: 10 };
  const { status, reads } = await open(page, { total: 40, paging });
  await expect(status).toHaveText('Showing 1–10 of 40');
  expect(new Set(reads.map((r) => r.get('limit'))), 'THE FIRST READ WAITS FOR THE SIZE').toEqual(new Set(['10']));
  // a page asking for more than the largest, opened at a page of its own by a link, with a slow answer of the sizes
  await page.goto('about:blank'); // a new document: nothing it read before is kept
  const other = await open(page, { total: 260, paging, props: { page_size: 100 }, to: 'page.sessions' });
  await page.route('**/v1/meta/learner*', async (route) => (await new Promise((r) => setTimeout(r, 600)), route.fallback()));
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=4'));
  await expect(other.status, 'A PAGE\'S OWN SIZE NEVER PASSES THE LARGEST').toHaveText('Showing 31–40 of 260');
  expect(new Set(other.reads.map((r) => `${r.get('offset')}/${r.get('limit')}`)), 'NO READ ABOVE THE LARGEST PAGE').toEqual(new Set(['30/10']));
});

test('paging: rows per page keeps the reader\'s place and is in the address', async ({ page }) => {
  const { status, pages, size, reads } = await open(page);
  await expect(size.locator('option')).toHaveText(['10', '25', '50', '100']);
  await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
  await pages.getByRole('button', { name: 'Page 3', exact: true }).click();
  await expect(status).toHaveText('Showing 51–75 of 260');
  await size.selectOption('10');
  await expect(status, 'THE FIRST ROW SHOWN STAYS ON THE PAGE').toHaveText('Showing 51–60 of 260');
  expect(await hash(page)).toBe('#/page.learners?list.page=6&list.size=10');
  await page.reload();
  await expect(status, 'A RELOAD KEEPS PAGE AND SIZE').toHaveText('Showing 51–60 of 260');
  expect(reads.at(-1)?.get('limit')).toBe('10');
});

for (const [name, base] of [['built', WEB], ['StrictMode', DEV]] as const)
  test(`paging: Back from another page gives the same page, sort, filter and search (${name})`, async ({ page }) => {
    const { list, status, pages, reads } = await open(page, { base });
    await list.getByRole('button', { name: /Last name/ }).click();
    await list.getByRole('button', { name: /Last name/ }).click();
    await list.getByRole('searchbox').fill('learner');
    await expect.poll(() => reads.at(-1)?.get('q')).toBe('learner');
    await list.getByLabel('Status').selectOption('active');
    await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
    await expect(status).toHaveText('Showing 26–50 of 173');
    const rows = await ids(page);
    const at = await hash(page);
    for (const part of ['list.page=2', 'list.sort=-last_name', 'list.f.status=active']) expect(at, 'THE ADDRESS HOLDS THE LIST').toContain(part);
    expect(at, 'THE TYPED SEARCH IS NOT IN THE ADDRESS').not.toContain('list.q');
    const depth = await page.evaluate(() => history.length);
    await page.evaluate(() => (location.hash = '#/page.sessions'));
    await expect(list).toHaveCount(0);
    expect(await page.evaluate(() => history.length), 'one step back per page, not per control').toBe(depth + 1);
    const before = reads.length;
    await page.goBack();
    await expect(status, 'BACK GIVES THE SAME PAGE').toHaveText('Showing 26–50 of 173');
    await expect.poll(() => ids(page)).toEqual(rows);
    await expect(list.getByRole('searchbox'), 'BACK GIVES THE SEARCH').toHaveValue('learner');
    await expect(list.getByLabel('Status')).toHaveValue('active');
    expect(new Set(reads.slice(before).map((r) => r.get('offset'))), 'never read from the first page on the way').toEqual(new Set(['25']));
  });

test('paging: a link with the list\'s place opens it there; the first page again when a filter, the search or the sort changes', async ({ page }) => {
  const { list, status, reads } = await open(page, { to: 'page.learners?list.page=3&list.sort=last_name' });
  await expect(status).toHaveText('Showing 51–75 of 260');
  expect(reads[0].get('offset')).toBe('50');
  await list.getByLabel('Status').selectOption('active');
  await expect(status, 'A FILTER GOES TO PAGE 1').toHaveText('Showing 1–25 of 173');
  expect(await hash(page)).not.toContain('list.page');
  await list.getByRole('button', { name: 'Page 2', exact: true }).click();
  await list.getByRole('searchbox').fill('0');
  await expect(status, 'A SEARCH GOES TO PAGE 1').toHaveText(/^Showing 1–25 of/);
  await list.getByRole('button', { name: 'Page 2', exact: true }).click();
  await list.getByRole('button', { name: /Last name/ }).click();
  await expect(status, 'A SORT GOES TO PAGE 1').toHaveText(/^Showing 1–25 of/);
});

test('paging: a row\'s drawer leaves the list where it is, and an earlier address of the page brings its own place', async ({ page }) => {
  const { status, pages } = await open(page);
  await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect(status).toHaveText('Showing 26–50 of 260');
  await page.evaluate(() => (location.hash = '#/page.learners?id=l-0030'));
  await expect.poll(() => hash(page), { message: 'A LINK THAT NAMES NO PLACE KEEPS THE LIST\'S' }).toBe('#/page.learners?id=l-0030&list.page=2');
  await expect(status).toHaveText('Showing 26–50 of 260');
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=5&list.sort=-last_name'));
  await expect(status, 'ANOTHER ADDRESS IS FOLLOWED, ITS SORT WITH ITS PAGE').toHaveText('Showing 101–125 of 260');
  await expect(page.locator('[data-node="list"] th[aria-sort="descending"]')).toHaveCount(1);
  await page.goBack();
  await expect(status).toHaveText('Showing 26–50 of 260');
  await expect(page.locator('[data-node="list"] th[aria-sort="descending"]')).toHaveCount(0);
});

test('paging: an address opened from another page wins over the sort the page was left with', async ({ page }) => {
  const { list, status, reads } = await open(page, { to: 'page.learners?list.page=4&list.sort=last_name' });
  await expect(status).toHaveText('Showing 76–100 of 260');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(list).toHaveCount(0);
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=2&list.sort=-last_name'));
  await expect(status).toHaveText('Showing 26–50 of 260');
  await expect(list.locator('th[aria-sort="descending"]'), 'THE ADDRESS WINS OVER WHAT THE PAGE HELD').toHaveCount(1);
  await expect.poll(() => reads.at(-1)?.get('sort')).toBe('-last_name');
  for (const part of ['list.page=2', 'list.sort=-last_name']) expect(await hash(page)).toContain(part);
});

test('paging: a name typed in a filter is not in the address, and Back gives it again', async ({ page }) => {
  const { list, status } = await open(page, { props: { filters: [{ field: 'status', label: 'Status' }, { field: 'last_name', label: 'Name' }] }, operators: { status: ['eq', 'in'], last_name: ['eq', 'in'] } });
  await expect(status).toHaveText('Showing 1–25 of 260');
  await list.locator('[data-filter-text="last_name"]').fill('Learner 0007');
  await page.keyboard.press('Enter');
  await expect(status).toHaveText('Showing 1–1 of 1');
  expect(await hash(page), 'A NAME TYPED IN A FILTER IS NOT IN THE ADDRESS').not.toContain('Learner');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(list).toHaveCount(0);
  await page.goBack();
  await expect(status, 'BACK GIVES THE TYPED FILTER').toHaveText('Showing 1–1 of 1');
  await expect(list.locator('[data-filter-text="last_name"]')).toHaveValue('Learner 0007');
});

test('paging: what a person typed is not given to the next one in the tab', async ({ page }) => {
  const as = (sub: string) => page.evaluate((t) => (sessionStorage.clear(), sessionStorage.setItem('s4.token', t)), `x.${Buffer.from(JSON.stringify({ sub })).toString('base64url')}.y`);
  const { list, status } = await open(page);
  const search = list.getByRole('searchbox');
  await as('person-a');
  await page.reload();
  await search.fill('Learner 0007');
  await expect(status).toHaveText('Showing 1–1 of 1');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(list).toHaveCount(0);
  await page.goBack();
  await expect(search, 'the same person has it again').toHaveValue('Learner 0007');
  await page.goForward();
  await expect(list).toHaveCount(0);
  await as('person-b');
  await page.reload();
  await page.goBack();
  await expect(status, 'WHAT ANOTHER PERSON TYPED IS NOT SHOWN').toHaveText('Showing 1–25 of 260');
  await expect(search).toHaveValue('');
});

test('paging: a filter the list does not offer is left out of a link', async ({ page }) => {
  const { status } = await open(page, { to: 'page.learners?list.f.level=middle' });
  await expect(status, 'NO FILTER WITHOUT ITS CONTROL').toHaveText('Showing 1–25 of 260');
  await expect.poll(() => hash(page)).not.toContain('level');
});

test('paging: the list keeps what the reader set while the browser refuses to change the address', async ({ page }) => {
  const { list, status } = await open(page);
  await list.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect(status).toHaveText('Showing 26–50 of 260');
  await page.evaluate(() => {
    (window as any).put = history.replaceState;
    history.replaceState = () => {
      throw new DOMException('too many', 'SecurityError');
    };
  });
  await list.getByLabel('Status').selectOption('active');
  await expect(status).toHaveText('Showing 1–25 of 173');
  await list.getByRole('button', { name: 'Page 3', exact: true }).click();
  await list.getByRole('button', { name: /Last name/ }).click();
  await expect(status, 'A REFUSED ADDRESS LOSES NOTHING').toHaveText('Showing 1–25 of 173');
  await page.evaluate(() => (history.replaceState = (window as any).put));
  await list.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect.poll(() => hash(page), { message: 'the next change writes it' }).toBe('#/page.learners?list.sort=last_name&list.page=2&list.f.status=active');
});

test('paging: Back pressed twice at once gives the place left first, also when that was the first page', async ({ page }) => {
  const { list, status } = await open(page);
  await expect(status).toHaveText('Showing 1–25 of 260');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(list).toHaveCount(0);
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=2&list.f.status=active'));
  await expect(status).toHaveText('Showing 26–50 of 173');
  await page.evaluate(() => (history.back(), history.back()));
  await expect(status, 'THE PLACE LEFT FIRST').toHaveText('Showing 1–25 of 260');
  expect(await hash(page)).toBe('#/page.learners');
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=4'));
  await expect(status).toHaveText('Showing 76–100 of 260');
  await page.goBack();
  await expect(status, 'BACK TO THE FIRST PAGE').toHaveText('Showing 1–25 of 260');
});

test('paging: a list that changes before it has read the new address leaves that address alone', async ({ page }) => {
  // the browser tells of a new address a moment after it changes: that moment is held open here
  await page.addInitScript(() => {
    const w = window as any;
    for (const name of ['hashchange', 'popstate']) addEventListener(name, (e) => w.held && e.stopImmediatePropagation(), true);
  });
  const { list, status } = await open(page);
  await expect(status).toHaveText('Showing 1–25 of 260');
  await page.evaluate(() => (((window as any).held = true), (location.hash = '#/page.learners?list.page=4')));
  await list.getByRole('button', { name: 'Page 2', exact: true }).click();
  await expect(status).toHaveText('Showing 26–50 of 260');
  expect(await hash(page), 'AN EARLIER PLACE IS NEVER WRITTEN OVER').toBe('#/page.learners?list.page=4');
  await page.evaluate(() => (((window as any).held = false), dispatchEvent(new HashChangeEvent('hashchange'))));
  await expect(status, 'then the list goes there').toHaveText('Showing 76–100 of 260');
});

test('paging: typing changes the address once it stops, not at each letter', async ({ page }) => {
  const { list, status } = await open(page);
  await expect(status).toHaveText('Showing 1–25 of 260');
  await page.evaluate(() => {
    const put = history.replaceState.bind(history);
    (window as any).puts = 0;
    history.replaceState = (...a) => ((window as any).puts++, put(...a));
  });
  await list.getByRole('searchbox').pressSequentially('learner 000', { delay: 20 });
  await expect(status).toHaveText('Showing 1–9 of 9');
  expect(await page.evaluate(() => (window as any).puts), 'ONE CHANGE OF THE ADDRESS PER SEARCH').toBeLessThanOrEqual(2);
});

test('paging: a page past the end goes to the last one', async ({ page }) => {
  const { status } = await open(page, { total: 40, to: 'page.learners?list.page=99' });
  await expect(status).toHaveText('Showing 26–40 of 40');
  await expect.poll(() => hash(page)).toContain('list.page=2');
  await page.evaluate(() => (location.hash = '#/page.learners?list.page=999999999'));
  await expect(status, 'a page no server can read').toHaveText('Showing 26–40 of 40');
});

test('paging: the whole pager by keyboard, focus kept at both ends, each part named for a screen reader', async ({ page }) => {
  const { status, pages, size, list } = await open(page, { total: 60 });
  const next = pages.getByRole('button', { name: 'Next' });
  await next.focus();
  await page.keyboard.press('Enter');
  await expect(status).toHaveText('Showing 26–50 of 60');
  await page.keyboard.press('Enter');
  await expect(status).toHaveText('Showing 51–60 of 60');
  await expect(next, 'THE LAST PAGE KEEPS THE FOCUS').toBeFocused();
  await expect(next).toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('Enter');
  await expect(status).toHaveText('Showing 51–60 of 60');
  await expect(pages.getByRole('button', { name: 'Page 3', exact: true })).toHaveAttribute('aria-current', 'page');
  await size.focus();
  await page.keyboard.press('Tab');
  await expect(pages.getByRole('button', { name: 'Previous' })).toBeFocused();
  await size.focus();
  await page.keyboard.press('End');
  await expect(status).toHaveText('Showing 1–60 of 60');
  await expect(size, 'the choice stays once every row fits').toHaveValue('100');
  await expect(list.locator('.pager').getByRole('status'), 'A SCREEN READER HEARS THE RANGE').toHaveCount(1);
});

for (const width of [375, 768, 1440] as const)
  test(`paging: at ${width} px the pager fits, and a new page starts at the list's top`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    const { list, pages, status } = await open(page);
    await expect(status).toHaveText('Showing 1–25 of 260');
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 'no horizontal overflow').toBeLessThanOrEqual(0);
    const next = pages.getByRole('button', { name: 'Next' });
    await next.scrollIntoViewIfNeeded();
    expect((await list.boundingBox())!.y).toBeLessThan(0);
    await next.click();
    await expect(status).toHaveText('Showing 26–50 of 260');
    await expect.poll(async () => (await list.boundingBox())!.y, { message: 'THE NEW PAGE STARTS AT THE TOP' }).toBeGreaterThanOrEqual(-1);
  });

test('paging: a page that asks for the simple pager keeps it: the range, Previous and Next, every row, no numbers', async ({ page }) => {
  const { list, pages, size } = await open(page, { total: 40, props: { pager: 'simple' } });
  const range = list.getByRole('status');
  await expect(range).toHaveText('1–25 of 40');
  await expect(pages.getByRole('button'), 'THE SIMPLE PAGER').toHaveText(['Previous', 'Next']);
  await expect(size, 'no choice of rows per page').toHaveCount(0);
  const first = await ids(page);
  await pages.getByRole('button', { name: 'Next' }).click();
  await expect(range).toHaveText('26–40 of 40');
  await expect(list.locator('[data-row]')).toHaveCount(15);
  expect(new Set([...first, ...(await ids(page))]).size, 'EVERY ROW ONCE').toBe(40);
  await expect(pages.getByRole('button', { name: 'Next' })).toBeDisabled();
  await pages.getByRole('button', { name: 'Previous' }).click();
  await expect(range).toHaveText('1–25 of 40');
});

test('paging: a list that remembers comes back with the size and the page the reader chose, in one read', async ({ page }) => {
  const { status, pages, size, reads } = await open(page, { props: { remember: 'session' } });
  await size.selectOption('10');
  await pages.getByRole('button', { name: 'Page 2', exact: true }).click();
  await pages.getByRole('button', { name: 'Page 3', exact: true }).click();
  await expect(status).toHaveText('Showing 21–30 of 260');
  await page.evaluate(() => (location.hash = '#/page.settings'));
  await expect(status).toHaveCount(0);
  const before = reads.length;
  await page.goBack();
  await expect(status, 'THE CHOSEN SIZE COMES BACK').toHaveText('Showing 21–30 of 260');
  await expect(size).toHaveValue('10');
  expect(reads.slice(before).map((r) => [r.get('offset'), r.get('limit')]), 'one read').toEqual([['20', '10']]);
});
