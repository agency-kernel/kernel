// rev8 #57 NIT 3: a kept list (`remember: session`) narrowed by the page's record is kept per record, and going from one
// record to another on the same page starts the list from that record's own kept state: the last record's search is
// neither shown nor written over the other record's. The report page's sibling list (`filter_from`), the records API
// mocked: rs1's section is in occurrence occ-7, rs9's in occ-9.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const OCC: Record<string, string> = { rs1: 'occ-7', rs9: 'occ-9' };

async function setUp(page: Page, panel = false) {
  const files: any = structuredClone(loadTenant(TENANT));
  const p = files.pages['page.report'];
  p.data = { section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
  p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
  p.layout.children[0].tabs[0].children.push({
    type: 'block',
    id: 'siblings',
    block: 'table@2',
    props: { query: 'q.report_sections.list', filter_from: { occurrence_id: 'section.occurrence_id' }, columns: [{ field: 'role', sort: true }, 'status'], search: {}, remember: 'session' },
  });
  // rev6 #195 MUST 2a: a panel over the kept list, so its filter is kept per record too
  if (panel)
    p.layout.children[0].tabs[0].children.push({ type: 'block', id: 'sib-panel', block: 'filter-panel@1', props: { targets: ['siblings'], title: 'Find sections', presentation: 'inline', fields: [{ field: 'progress', kind: 'chips' }] } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const lists: URLSearchParams[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      // the panel's field is served with `in` (a panel shows only what the list serves)
      if (entity === 'report_section') m.list.operators = { progress: ['in'] };
      return json(route, 200, m);
    }
    if (kind === 'records' && entity === 'report_section' && id) return json(route, 200, { id, role: 'tutor', status: 'draft', occurrence_id: OCC[id] ?? null });
    if (kind === 'records' && entity === 'report_section' && !id) {
      lists.push(u.searchParams);
      return json(route, 200, { items: [{ id: `row-${u.searchParams.get('f.occurrence_id')}`, role: 'coordinator', status: 'submitted' }], total: 1, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { lists };
}

test('table remount: going to another record starts its kept list afresh, and coming back restores the first', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  const box = table.getByRole('searchbox');
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await box.fill('tut');
  await expect.poll(() => lists.some((x) => x.get('q') === 'tut' && x.get('f.occurrence_id') === 'occ-7')).toBe(true);
  // another record of the same page: its list is its own, without rs1's search
  await page.evaluate(() => (location.hash = '#/page.report?id=rs9'));
  await expect(table.locator('[data-row="row-occ-9"]')).toBeVisible();
  await expect(box, 'TABLE REMOUNT: ANOTHER RECORD STARTS WITHOUT THE LAST SEARCH').toHaveValue('');
  await page.waitForTimeout(400);
  expect(lists.some((x) => x.get('q') === 'tut' && x.get('f.occurrence_id') === 'occ-9'), 'TABLE REMOUNT: THE LAST SEARCH IS NOT ASKED FOR ANOTHER RECORD').toBe(false);
  // back on rs1: what was kept for it comes back
  await page.evaluate(() => (location.hash = '#/page.report?id=rs1'));
  await expect(box, 'TABLE REMOUNT: THE FIRST RECORD KEEPS ITS SEARCH').toHaveValue('tut');
  // rs9's entry was not written with rs1's search
  const kept = await page.evaluate(() => Object.entries(sessionStorage).filter(([k]) => k.includes('siblings')).map(([k, v]) => [k, v]));
  expect(kept.filter(([k, v]) => k.includes('occ-9') && v.includes('"tut"')), 'TABLE REMOUNT: NO OTHER RECORD WRITTEN WITH THE SEARCH').toEqual([]);
});

// rev8 #82 MUST 1: the page reading its record again (here a change of its own parameters, as the Write button makes)
// keeps the list the reader is using: the same search box, its text, nothing mounted anew.
test('table remount: the same record read again keeps the list mounted', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  const box = table.getByRole('searchbox');
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await box.fill('tu');
  await expect.poll(() => lists.some((x) => x.get('q') === 'tu')).toBe(true);
  await box.evaluate((el) => ((el as any).__same = true));
  await page.evaluate(() => (location.hash = '#/page.report?id=rs1&write=rs1'));
  await page.waitForTimeout(300);
  await page.evaluate(() => (location.hash = '#/page.report?id=rs1'));
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await page.waitForTimeout(300);
  expect(await table.getByRole('searchbox').evaluate((el) => (el as any).__same === true), 'TABLE REMOUNT: THE SAME RECORD KEEPS THE LIST MOUNTED').toBe(true);
  await expect(table.getByRole('searchbox')).toHaveValue('tu');
  // no entry is written under the bare list id
  const bare = await page.evaluate(() => Object.keys(sessionStorage).filter((k) => /siblings$/.test(k)));
  expect(bare, 'TABLE REMOUNT: NOTHING KEPT UNDER THE BARE LIST ID').toEqual([]);
});

// rev8 #82 MUST 2: the sort lives in page state; another record starts with its own kept sort (here none), and the
// first record gets its sort back.
test('table remount: another record starts with its own sort, and the first gets its sort back', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await table.getByRole('button', { name: /Role/ }).first().click();
  await expect.poll(() => lists.filter((x) => x.get('f.occurrence_id') === 'occ-7').at(-1)?.get('sort') ?? '').toContain('role');
  await page.evaluate(() => (location.hash = '#/page.report?id=rs9'));
  await expect(table.locator('[data-row="row-occ-9"]')).toBeVisible();
  await expect.poll(() => lists.filter((x) => x.get('f.occurrence_id') === 'occ-9').at(-1)?.get('sort') ?? '', { message: 'TABLE REMOUNT: ANOTHER RECORD STARTS WITHOUT THE LAST SORT' }).toBe('');
  await page.waitForTimeout(300);
  const nine = await page.evaluate(() => Object.entries(sessionStorage).filter(([k]) => k.includes('occ-9')).map(([, v]) => v));
  expect(nine.filter((v) => v.includes('role')), 'TABLE REMOUNT: THE OTHER RECORD KEEPS NO SORT IT WAS NOT GIVEN').toEqual([]);
  await page.evaluate(() => (location.hash = '#/page.report?id=rs1'));
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await expect.poll(() => lists.filter((x) => x.get('f.occurrence_id') === 'occ-7').at(-1)?.get('sort') ?? '', { message: 'TABLE REMOUNT: THE FIRST RECORD GETS ITS SORT BACK' }).toContain('role');
});

// rev6 #195 MUST 2a: the filter as the sort: another record starts with its own kept filter (here none), and the
// first record gets its filter back.
test('table remount: G-PCW-25 another record starts with its own filter, and the first gets its filter back', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists } = await setUp(page, true);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  const panel = page.getByRole('region', { name: 'Find sections' });
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await panel.getByRole('button').filter({ hasText: /ahead/i }).first().click();
  const last = (occ: string) => lists.filter((x) => x.get('f.occurrence_id') === occ).at(-1)?.get('filter') ?? '';
  await expect.poll(() => last('occ-7')).toContain('ahead');
  await page.evaluate(() => (location.hash = '#/page.report?id=rs9'));
  await expect(table.locator('[data-row="row-occ-9"]')).toBeVisible();
  await expect.poll(() => last('occ-9'), { message: 'G-PCW-25 REMOUNT: ANOTHER RECORD STARTS WITHOUT THE LAST FILTER' }).toBe('');
  await page.waitForTimeout(300);
  const nine = await page.evaluate(() => Object.entries(sessionStorage).filter(([k]) => k.includes('occ-9')).map(([, v]) => v));
  expect(nine.filter((v) => v.includes('ahead')), 'G-PCW-25 REMOUNT: THE OTHER RECORD KEEPS NO FILTER IT WAS NOT GIVEN').toEqual([]);
  await page.evaluate(() => (location.hash = '#/page.report?id=rs1'));
  await expect(table.locator('[data-row="row-occ-7"]')).toBeVisible();
  await expect.poll(() => last('occ-7'), { message: 'G-PCW-25 REMOUNT: THE FIRST RECORD GETS ITS FILTER BACK' }).toContain('ahead');
});
