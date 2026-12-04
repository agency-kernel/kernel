// import@1 (block B5) end to end against the real kernel API: the people directory (`individual`) of one kind. The
// block is added to the learners page of agency A, compiled as the product app compiles (no compile-time access
// answers: every block is in the document) and served in place of the built page; every `/v1` call reaches the
// seeded server. The template is the export's header row; the rows go in through one real bulk create job with the
// page's site and the kind fixed on every row; the bad row shows the server's reason; a reader the server does not let
// create sees no import, and the route refuses them.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { signIn } from '../sign-in';

type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
const TENANT = 'oakridge-tutoring';
const seeded = (): Seeded => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'));
const FIELDS = ['last_name', 'first_name'];

/** Serves the learners page with the import block for people of kind `tutor` at the north site. */
async function withImport(page: Page, site: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift({
    type: 'block',
    id: 'imp',
    block: 'import@1',
    props: { command: 'individual.create', fields: FIELDS, values: { site_id: `'${site}'`, kind: "'tutor'" }, title: 'Import tutors' },
  });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    const doc = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }, { unsafeMutation: 'allow_all' }).doc;
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(doc) });
  });
}

async function open(page: Page, role: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, seeded()[TENANT].tokens[role]);
  await page.goto(`/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/page.learners`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return errors;
}

/** Cells of a CSV header line (quotes removed), for comparing the template with the export. */
const headerCells = (csv: string) =>
  csv
    .replace(/^﻿/, '')
    .split(/\r?\n/)[0]
    .split(',')
    .map((c) => c.replace(/^"|"$/g, ''));

test('a manager imports tutors: template from the export, one bad row with its reason, kind and site fixed', async ({ page, request }) => {
  const s = seeded()[TENANT];
  const auth = { authorization: `Bearer ${s.tokens.manager}` };
  const tag = `Imp${Date.now().toString(36)}`;
  await withImport(page, s.ids.north);
  const errors = await open(page, 'manager');
  await page.getByRole('button', { name: 'Import tutors' }).click();
  const dlg = page.getByRole('dialog', { name: 'Import tutors' });
  await expect(dlg).toBeVisible();

  // The template is the export's header row for the same columns.
  await dlg.getByRole('button', { name: 'Download the template' }).click();
  const tpl: string = await page.evaluate(() => (globalThis as any).__lastTemplate);
  const exp = await request.get(`/v1/records/individual/export.csv?fields=${FIELDS.join(',')}`, { headers: auth });
  expect(exp.status()).toBe(200);
  expect(headerCells(tpl)).toEqual(headerCells(await exp.text()));

  // Three rows, the second with a one-letter last name; a Kind column is not the template's and is left out.
  const [last, first] = headerCells(tpl);
  const csv = `${last},${first},Kind\r\n${tag}a,Alma,staff\r\nX,Bo,staff\r\n${tag}c,Cyd,learner\r\n`;
  await dlg.getByLabel('CSV file').setInputFiles({ name: 'tutors.csv', mimeType: 'text/csv', buffer: Buffer.from(csv) });
  await expect(dlg.getByRole('status')).toContainText('3 rows read.');
  await expect(dlg.getByRole('status')).toContainText('Column "Kind" is not one of the template\'s');
  const sent = page.waitForRequest((r) => r.url().endsWith('/v1/bulk/individual/create') && r.method() === 'POST');
  await dlg.getByRole('button', { name: 'Import 3 rows' }).click();
  const body = (await sent).postDataJSON();
  expect(body.items).toHaveLength(3);
  for (const it of body.items) expect(it.fields).toMatchObject({ site_id: s.ids.north, kind: 'tutor' });

  await expect(dlg.getByRole('table')).toBeVisible({ timeout: 20_000 });
  await expect(dlg.getByRole('table').locator('caption')).toHaveText('2 added, 1 refused');
  await expect(dlg.locator('tr[data-row="2"]')).toHaveAttribute('data-ok', 'yes');
  await expect(dlg.locator('tr[data-row="4"]')).toHaveAttribute('data-ok', 'yes');
  await expect(dlg.locator('tr[data-row="3"]')).toHaveAttribute('data-ok', 'no');
  // The bad row shows the server's reason, in the server's words.
  const meta = await (await request.get('/v1/meta/individual?locale=en', { headers: auth })).json();
  const text = meta.messages?.['reason.individual.name_too_short'];
  expect(typeof text).toBe('string');
  await expect(dlg.locator('tr[data-row="3"] td')).toHaveText(text);

  // What the server holds: the two good rows, tutors at the north site; the bad row made nothing.
  const list = await (await request.get(`/v1/records/individual?q=${tag}&limit=10`, { headers: auth })).json();
  expect(list.items.map((x: any) => [x.last_name, x.kind, x.site_id]).sort()).toEqual([
    [`${tag}a`, 'tutor', s.ids.north],
    [`${tag}c`, 'tutor', s.ids.north],
  ]);
  expect(errors).toEqual([]);
});

test('a reader the server does not let create sees no import, and the bulk route refuses them', async ({ page, request }) => {
  const s = seeded()[TENANT];
  await withImport(page, s.ids.north);
  const tok = s.tokens.tutor;
  // The server's answer first: no create right on people for a tutor.
  const list = await request.get('/v1/records/individual?limit=1', { headers: { authorization: `Bearer ${tok}` } });
  if (list.ok()) expect((await list.json()).can?.create).not.toBe(true);
  const errors = await open(page, 'tutor');
  // The page rendered (the block is in its document) and the import button never shows.
  await expect(page.locator('[data-node="imp"]')).toHaveCount(0);
  await page.waitForLoadState('networkidle');
  await expect(page.getByRole('button', { name: 'Import tutors' })).toHaveCount(0);
  const r = await request.post('/v1/bulk/individual/create', {
    headers: { authorization: `Bearer ${tok}`, 'content-type': 'application/json' },
    data: { items: [{ fields: { site_id: s.ids.north, kind: 'tutor', first_name: 'Nope', last_name: 'Never' } }] },
  });
  expect(r.status()).not.toBe(202);
  const mgr = { authorization: `Bearer ${s.tokens.manager}` };
  const none = await (await request.get('/v1/records/individual?q=Never&limit=10', { headers: mgr })).json();
  expect(none.items).toEqual([]);
  expect(errors).toEqual([]);
});
