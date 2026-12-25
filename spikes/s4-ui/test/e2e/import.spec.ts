// import@1 (block B5) in the browser, against the planned bulk create contract (D18): the template is the export's
// header row; a chosen file is parsed in the page; Import sends one bulk create job whose items are the rows; the job
// is read until it settles and each row shows its result (added, or the server's reason at that row). Native
// harness: the same flow with pasted text. The block is added to oakridge's learners page; the API is mocked.
import { readFileSync } from 'node:fs';
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { readXlsx, writeTemplate } from '../../web/src/blocks/import/sheet.ts';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CSV = 'Last name,First name,Level,Shoe size\r\nDoe,Jo,middle,41\r\n"Roe, Jr",Sam,kindergarten,\r\n';

async function setUp(page: Page, creates = true) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift({ type: 'block', id: 'imp', block: 'import@1', props: { command: 'learner.create', fields: ['last_name', 'first_name', 'level'], values: { site_id: "'s1'" } } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const sent: any[] = [];
  let reads = 0;
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, jid] = u.pathname.split('/').filter(Boolean);
    if (kind === 'bulk' && route.request().method() === 'POST') {
      sent.push({ path: u.pathname, query: u.search, body: route.request().postDataJSON() });
      return json(route, 202, { id: 'j1', entity, command: id, state: 'pending', total: 2, processed: 0, results: [] });
    }
    if (kind === 'bulk' && id === 'jobs' && jid === 'j1') {
      reads++;
      if (reads < 2) return json(route, 200, { id: 'j1', entity, command: 'create', state: 'running', total: 2, processed: 1, results: [{ item: 0, id: 'r1', outcome: 'ok' }] });
      return json(route, 200, {
        id: 'j1', entity, command: 'create', state: 'done', total: 2, processed: 2,
        results: [{ item: 0, id: 'r1', outcome: 'ok' }, { item: 1, outcome: 'refused', code: 'filter.not_an_option', params: { field: 'level' }, errors: [] }],
      });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: { create: creates } });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { sent };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

const EXPECTED_ITEMS = [
  { fields: { site_id: 's1', last_name: 'Doe', first_name: 'Jo', level: 'middle' } },
  { fields: { site_id: 's1', last_name: 'Roe, Jr', first_name: 'Sam', level: 'kindergarten' } },
];

test('web: template, file parsed in the page, one bulk create job, a result per row', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  await page.getByRole('button', { name: 'Import from a file' }).click();
  const dlg = page.getByRole('dialog', { name: 'Import from a file' });
  await expect(dlg).toBeVisible();
  await dlg.getByRole('button', { name: 'CSV template' }).click();
  expect(await page.evaluate(() => (globalThis as any).__lastTemplate)).toBe('Last name,First name,Level\r\n');
  await dlg.getByLabel('CSV file').setInputFiles({ name: 'learners.csv', mimeType: 'text/csv', buffer: Buffer.from(CSV) });
  await expect(dlg.getByRole('status')).toContainText('2 rows read.');
  await expect(dlg.getByRole('status')).toContainText('Column "Shoe size" is not one of the template\'s');
  expect(api.sent).toEqual([]); // nothing sent before Import
  await dlg.getByRole('button', { name: 'Import 2 rows' }).click();
  await expect(dlg.getByRole('table')).toBeVisible({ timeout: 10_000 });
  expect(api.sent).toEqual([{ path: '/v1/bulk/learner/create', query: '', body: { items: EXPECTED_ITEMS } }]);
  await expect(dlg.getByRole('table').locator('caption')).toHaveText('1 added, 1 refused');
  await expect(dlg.locator('tr[data-row="2"] td')).toHaveText('Added');
  await expect(dlg.locator('tr[data-row="3"]')).toHaveAttribute('data-ok', 'no');
  await dlg.getByRole('button', { name: 'Exit' }).click();
  await expect(dlg).toBeHidden();
  expect(errors).toEqual([]);
});

test('web: the Excel template opens with its drop-down, an Excel file is previewed, then imported', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  await page.getByRole('button', { name: 'Import from a file' }).click();
  const dlg = page.getByRole('dialog', { name: 'Import from a file' });
  const saved = page.waitForEvent('download');
  await dlg.getByRole('button', { name: 'Excel template' }).click();
  const file = await saved;
  expect(file.suggestedFilename()).toBe('imp-template.xlsx');
  const bytes = new Uint8Array(readFileSync(await file.path()));
  expect((await readXlsx(bytes)).rows).toEqual([['Last name', 'First name', 'Level']]);
  expect(new TextDecoder().decode(bytes)).toContain('type="list"');
  // no workbook: said, and nothing to import
  const choose = (name: string, buffer: Buffer) => dlg.getByLabel('CSV file').setInputFiles({ name, mimeType: 'application/octet-stream', buffer });
  await choose('broken.xlsx', Buffer.from(bytes.slice(0, 200)));
  await expect(dlg.getByRole('alert')).toContainText('This file cannot be read');
  const people = writeTemplate(['Last name', 'First name', 'Level'].map((label) => ({ label, options: [] })), 1, [['Doe', 'Jo', 'middle'], ['Roe, Jr', 'Sam', 'kindergarten']]);
  await choose('people.xlsx', Buffer.from(people));
  await expect(dlg.getByRole('status')).toContainText('2 rows read.');
  await dlg.getByRole('button', { name: 'Preview' }).click();
  await expect(dlg.getByRole('table').locator('caption')).toHaveText('1 can be added, 1 would be refused', { timeout: 10_000 });
  await expect(dlg.locator('tr[data-row="2"] td')).toHaveText('Can be added');
  await dlg.getByRole('button', { name: 'Import 2 rows' }).click();
  await expect(dlg.getByRole('table').locator('caption')).toHaveText('1 added, 1 refused', { timeout: 10_000 });
  expect(api.sent.map((x) => [x.query, x.body])).toEqual([['?dry_run=true', { items: EXPECTED_ITEMS }], ['', { items: EXPECTED_ITEMS }]]);
  expect(errors).toEqual([]);
});

test('web: a file read late does not replace the one chosen after it, nor come back once the dialog is closed', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  // a file over 1,000 bytes is read slowly, as a large one is
  await page.addInitScript(() => {
    const read = Blob.prototype.arrayBuffer;
    Blob.prototype.arrayBuffer = async function (this: Blob) {
      if (this.size > 1000) await new Promise((go) => setTimeout(go, 800)), ((globalThis as any).__late = ((globalThis as any).__late ?? 0) + 1);
      return read.call(this);
    };
  });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const dlg = page.getByRole('dialog', { name: 'Import from a file' });
  const choose = (name: string, text: string) => dlg.getByLabel('CSV file').setInputFiles({ name, mimeType: 'text/csv', buffer: Buffer.from(text) });
  const wrong = `Last name,Level\n${Array.from({ length: 45 }, (_, i) => `wrong person ${i},middle`).join('\n')}`;
  const late = (n: number) => page.waitForFunction((n) => (globalThis as any).__late === n, n).then(() => page.waitForTimeout(200));
  await page.getByRole('button', { name: 'Import from a file' }).click();
  await choose('wrong.csv', wrong);
  await choose('right.csv', CSV);
  await expect(dlg.getByRole('status')).toContainText('2 rows read.');
  await late(1);
  expect(await dlg.getByRole('status').textContent(), 'THE WRONG FILE').toContain('2 rows read.');
  // the rows of the file before are not offered while the next one is read
  await choose('wrong.csv', wrong);
  await expect(dlg.getByRole('button', { name: /^Import \d+ rows$/ }), 'THE FILE BEFORE').toHaveCount(0, { timeout: 500 });
  await dlg.getByRole('button', { name: 'Exit' }).click();
  await late(2);
  await page.getByRole('button', { name: 'Import from a file' }).click();
  await expect(dlg).toBeVisible();
  await expect(dlg.getByRole('status'), 'A CLOSED DIALOG').toHaveCount(0);
  expect(api.sent).toEqual([]);
  expect(errors).toEqual([]);
});

test('web: a file over 50 rows sends nothing', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  await page.getByRole('button', { name: 'Import from a file' }).click();
  const dlg = page.getByRole('dialog', { name: 'Import from a file' });
  const big = `Last name,Level\n${Array.from({ length: 51 }, (_, i) => `n${i},middle`).join('\n')}`;
  await dlg.getByLabel('CSV file').setInputFiles({ name: 'big.csv', mimeType: 'text/csv', buffer: Buffer.from(big) });
  await expect(dlg.getByRole('status')).toContainText('The file has 51 rows; at most 50 can be imported at once.');
  await expect(dlg.getByRole('button', { name: /^Import \d+ rows$/ })).toBeDisabled();
  expect(api.sent).toEqual([]);
  expect(errors).toEqual([]);
});

test('web: a reader the server does not let create gets no import, though the block is compiled in', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, false);
  // Both answers the block waits for have arrived before looking: the entity meta and the list's `can.create`.
  const answered = Promise.all([
    page.waitForResponse((r) => r.url().includes('/v1/meta/learner')),
    page.waitForResponse((r) => /\/v1\/records\/learner\?limit=1$/.test(r.url())),
  ]);
  const errors = await open(page, WEB);
  await answered;
  await expect(page.locator('.app[data-state="ready"]')).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.getByRole('button', { name: 'Import from a file' })).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('native: pasted CSV, the same job and per-row results', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, NATIVE);
  const r = page.getByRole('region', { name: 'Import from a file' });
  await r.getByLabel('CSV text').fill(CSV);
  await r.getByRole('button', { name: 'Check' }).click();
  await expect(r.getByRole('status')).toContainText('2 rows read.');
  await r.getByRole('button', { name: 'Import 2 rows' }).click();
  await expect(r.getByRole('listitem')).toHaveCount(2, { timeout: 10_000 });
  expect(api.sent[0].body).toEqual({ items: EXPECTED_ITEMS });
  await expect(r.getByRole('listitem').first()).toHaveText('Row 2: Added');
  expect(errors).toEqual([]);
});
