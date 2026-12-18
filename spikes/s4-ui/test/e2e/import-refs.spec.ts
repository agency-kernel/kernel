// G-PCA-4 in the browser: an import names each learner's group by the group's name. The block is added to oakridge's
// learners page with `refs: { group_id: { query: q.cohorts.list } }`; the API is mocked, the groups list being the
// rows the reader may read. A name matching one group goes as its id; an unknown name is reported at its row and the
// row is not sent.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const COHORTS = [
  { id: '00000000-0000-4000-8000-0000000c0001', name: 'Tuesday group' },
  { id: '00000000-0000-4000-8000-0000000c0002', name: 'Thursday group' },
];
const CSV = 'Last name,Group\r\nDoe, thursday GROUP \r\nRoe,Sunday group\r\n';

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift({
    type: 'block',
    id: 'imp',
    block: 'import@1',
    props: { command: 'learner.create', fields: ['last_name', 'group_id'], values: { site_id: "'s1'" }, refs: { group_id: { query: 'q.cohorts.list' } } },
  });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const sent: any[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id, jid] = u.pathname.split('/').filter(Boolean);
    if (kind === 'bulk' && route.request().method() === 'POST') {
      sent.push(route.request().postDataJSON());
      return json(route, 202, { id: 'j1', entity, command: id, state: 'pending', total: 1, processed: 0, results: [] });
    }
    if (kind === 'bulk' && id === 'jobs' && jid === 'j1') return json(route, 200, { id: 'j1', entity, command: 'create', state: 'done', total: 1, processed: 1, results: [{ item: 0, id: 'r1', outcome: 'ok' }] });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'cohort' && !id) return json(route, 200, { items: COHORTS, total: COHORTS.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: { create: true } });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { sent };
}

test('web: a group named in the file goes as its id; a name matching no group is reported and its row left out', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  await page.getByRole('button', { name: 'Import from a file' }).click();
  const dlg = page.getByRole('dialog', { name: 'Import from a file' });
  await dlg.getByLabel('CSV file').setInputFiles({ name: 'learners.csv', mimeType: 'text/csv', buffer: Buffer.from(CSV) });
  await expect(dlg.getByRole('status')).toContainText('1 rows read.');
  await expect(dlg.getByRole('status').locator('[data-code="import.ref_unknown"]')).toContainText('Row 3: "Sunday group"');
  await dlg.getByRole('button', { name: 'Import 1 rows' }).click();
  await expect(dlg.getByRole('table')).toBeVisible({ timeout: 10_000 });
  expect(api.sent, 'G-PCA-4: the group goes as its id, the unknown one not at all').toEqual([{ items: [{ fields: { site_id: 's1', last_name: 'Doe', group_id: COHORTS[1].id } }] }]);
  expect(errors).toEqual([]);
});
