// G81: a child table narrowed to the page's record. The report page reads its section as the page record (`section`)
// and lists the session's other report sections by the section's `occurrence_id` (`filter_from`), a field of the record,
// not the route's id. The list is asked with that value as an equality filter (the server applies the reader's view to
// it), only once the record has it: a record without the value shows the table empty and never asks the list
// unfiltered. Documents are compiled here and served with page.route, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, section: Record<string, unknown>) {
  const files: any = structuredClone(loadTenant(TENANT));
  const p = files.pages['page.report'];
  p.data = { section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
  p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
  p.layout.children[0].tabs[0].children.push({
    type: 'block',
    id: 'siblings',
    block: 'table@2',
    props: { query: 'q.report_sections.list', filter_from: { occurrence_id: 'section.occurrence_id' }, columns: ['role', 'status'], search: {}, export: {} },
  });
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const lists: URLSearchParams[] = [];
  const exports: URLSearchParams[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'report_section' && id === 'export.csv') return (exports.push(u.searchParams), route.fulfill({ status: 200, contentType: 'text/csv', body: 'id\nrs2\n' }));
    if (kind === 'records' && entity === 'report_section' && id) return json(route, 200, { id, role: 'tutor', status: 'draft', ...section });
    if (kind === 'records' && entity === 'report_section' && !id) {
      lists.push(u.searchParams);
      // the mock answers the narrowed list only: an unfiltered ask would show "Other" in the table
      const narrowed = u.searchParams.get('f.occurrence_id') === 'occ-7';
      return json(route, 200, { items: narrowed ? [{ id: 'rs2', role: 'coordinator', status: 'submitted' }] : [{ id: 'rsX', role: 'Other', status: 'draft' }], total: 1, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { lists, exports };
}

test('G81: a child table lists the rows of the page record by a field of the record, not the route id', async ({ page }) => {
  const { lists, exports } = await setUp(page, { occurrence_id: 'occ-7' });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  await expect.poll(() => lists.length, 'the list was asked').toBeGreaterThan(0);
  // a search typed in the table keeps the record's narrowing
  await table.getByRole('searchbox').fill('tut');
  await expect.poll(() => lists.some((x) => x.get('q') === 'tut')).toBe(true);
  for (const x of lists) expect(x.get('f.occurrence_id'), 'every ask of the list is narrowed by the record value (no unfiltered list)').toBe('occ-7');
  await expect(table.locator('[data-row="rs2"]')).toBeVisible();
  await expect(table.locator('[data-row="rsX"]')).toHaveCount(0);
  // the export asks the rows the table shows: narrowed by the record too
  await table.getByRole('button', { name: /export/i }).click();
  await expect.poll(() => exports.length).toBe(1);
  expect(exports[0].get('f.occurrence_id'), 'the export is narrowed by the record value').toBe('occ-7');
});

test('G81: a record without the value shows the table empty and never asks the list unfiltered', async ({ page }) => {
  const { lists } = await setUp(page, { occurrence_id: null });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.report?id=rs1`);
  const table = page.locator('[data-node="siblings"]');
  // the record is on screen (its detail rendered), so the table has read it
  await expect(page.locator('[data-node="detail"][data-record="rs1"]')).toBeVisible();
  await expect(table).toBeVisible();
  await page.waitForTimeout(500);
  expect(lists.map((x) => x.toString()), 'a list without its record value is never asked').toEqual([]);
  await expect(table.locator('[data-row]')).toHaveCount(0);
});
