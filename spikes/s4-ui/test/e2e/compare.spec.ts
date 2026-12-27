// compare@1 (G-PCL-22): the report page lists the session's report sections side by side, one column per record in the
// list's order and one row per field. The list is asked narrowed to the page's record, for as many records as are
// drawn; a phone lists each field with its value per record and nothing scrolls sideways; a failed read says so.
import { test, expect, type Page, type Route } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { parse } from 'yaml';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const NODE = parse(readFileSync(new URL('../../web/src/blocks/compare/examples.yaml', import.meta.url), 'utf8')).cases[0].node;
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function open(page: Page, o: { rows?: object[]; total?: number; status?: number; occurrence?: string | null; base?: string; client?: string; slow?: (id: string) => number } = {}) {
  const rows = o.rows ?? [
    { id: 'rs1', role: 'tutor', status: 'returned', returned_reason: 'Too short', submitted_at: '2026-10-01T10:00:00Z' },
    { id: 'rs2', role: 'coordinator', status: 'submitted', returned_reason: null, submitted_at: '2026-12-01T10:00:00Z' },
  ];
  const files: any = structuredClone(loadTenant(TENANT));
  const p = files.pages['page.report'];
  p.data = { section: { query: 'q.report_section.one', args: { id: 'params.id' } } };
  p.layout.children[0].tabs = p.layout.children[0].tabs.filter((t: any) => t.id !== 'history');
  p.layout.children[0].tabs[0].children.push(structuredClone(NODE));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === (o.client ?? 'web-1'))!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/${client.id}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: URLSearchParams[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'report_section' && id) return json(route, 200, { id, role: 'tutor', status: 'draft', occurrence_id: id === 'rs2' ? 'occ-8' : o.occurrence === undefined ? 'occ-7' : o.occurrence });
    if (kind === 'records' && entity === 'report_section') {
      asked.push(u.searchParams);
      const of = u.searchParams.get('f.occurrence_id')!;
      await new Promise((r) => setTimeout(r, o.slow?.(of) ?? 0));
      if (of === 'occ-8') return json(route, 200, { items: [{ ...rows[0], id: 'other', returned_reason: 'Of the other session' }], total: 1, can: {} });
      return o.status ? json(route, o.status, { code: 'internal.error', params: {} }) : json(route, 200, { items: rows, total: o.total ?? rows.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${o.base ?? WEB}/?tenant=${TENANT}&roles=coordinator&client=${client.id}&locale=en#/page.report?id=rs1`);
  if (!o.base) await expect(page.locator('[data-node="detail"][data-record="rs1"]')).toBeVisible();
  return { block: page.locator('[data-node="compare"]'), asked };
}

test('one column per record, one row per field, asked narrowed and only as many as drawn', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  const { block, asked } = await open(page, { total: 5 });
  await expect(block.locator('thead th[data-record]')).toHaveCount(2);
  expect(await block.locator('thead th[data-record]').evaluateAll((x) => x.map((e) => e.getAttribute('data-record'))), 'COMPARE: THE ORDER OF THE LIST').toEqual(['rs1', 'rs2']);
  // each column names its record: the heading by its label, the date under it
  await expect(block.locator('thead th[data-record]').first(), 'COMPARE: A COLUMN NAMES ITS RECORD').toHaveText(/tutor.*Oct/i);
  await expect(block.locator('thead th[data-record]').nth(1)).toHaveText(/coordinator.*Dec/i);
  await expect(block.getByRole('rowheader', { name: 'Why it was sent back' })).toBeVisible();
  await expect(block.locator('.compare-section'), 'COMPARE: A SECTION SAYS ITS NAME').toHaveText('The session');
  await expect(block.locator('tr[data-field="returned_reason"] td').first(), 'COMPARE: ITS OWN VALUE').toHaveText('Too short');
  await expect(block.locator('tr[data-field="returned_reason"] td').nth(1)).toHaveText('—');
  await expect(block.locator('[data-left-out]'), 'COMPARE: SAYS WHAT IS LEFT OUT').toHaveText('3 more not shown');
  expect(asked.length).toBeGreaterThan(0);
  for (const a of asked) expect([a.get('f.occurrence_id'), a.get('limit')], 'COMPARE: NARROWED AND LIMITED').toEqual(['occ-7', '3']);
});

test('a page record without the value asks nothing and shows the empty text', async ({ page }) => {
  const { block, asked } = await open(page, { occurrence: null });
  await expect(block.locator('[data-empty]')).toBeVisible();
  expect(asked.length, 'COMPARE: NEVER ASKED UNFILTERED').toBe(0);
});

test('a failed read says so, never an empty list', async ({ page }) => {
  const { block } = await open(page, { status: 500 });
  await expect(block.getByRole('alert')).toBeVisible();
  await expect(block.locator('[data-empty]')).toHaveCount(0);
});

test('a phone lists each field with its value per record, nothing wider than the screen', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const { block } = await open(page);
  const reason = block.locator('[data-field="returned_reason"]');
  await expect(reason.locator('dd'), 'COMPARE: A PHONE LISTS EACH RECORD').toHaveText(['Too short', '—']);
  await expect(reason.locator('dt'), 'COMPARE: A PHONE NAMES EACH RECORD').toHaveText([/tutor.*Oct/i, /coordinator.*Dec/i]);
  await expect(block.getByRole('heading', { name: 'Why it was sent back' })).toBeVisible();
  await expect(block.locator('table'), 'COMPARE: NO COLUMNS ON A PHONE').toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), 'COMPARE: NO SIDEWAYS SCROLL').toBe(true);
});

test('another record: the one before is gone while its list is asked for', async ({ page }) => {
  const { block } = await open(page, { slow: (of) => (of === 'occ-8' ? 2000 : 0) });
  await expect(block.getByText('Too short')).toBeVisible();
  await page.evaluate(() => (location.hash = location.hash.replace('id=rs1', 'id=rs2')));
  await expect(page.locator('[data-node="detail"][data-record="rs2"]')).toBeVisible();
  await expect(block.getByText('Too short'), 'COMPARE: THE RECORD BEFORE, UNDER THE NEW ONE').toHaveCount(0, { timeout: 800 });
  await expect(block.getByText('Of the other session')).toBeVisible();
});

test('the native app draws it: each field, its value under each record', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { asked } = await open(page, { base: NATIVE, client: 'native-1.4', total: 5 });
  const block = page.getByTestId('node-compare');
  for (const t of ['Why it was sent back', 'Too short', '3 more not shown']) await expect(block.getByText(t), `COMPARE NATIVE: ${t}`).toBeVisible();
  for (const a of asked) expect([a.get('f.occurrence_id'), a.get('limit')]).toEqual(['occ-7', '3']);
});
