// Both times (k-timezone-badge, rev8 #109): the host takes the agency's times from the meta and every block formats
// with them. The reader is in New York, the agency in Paris; the records API is mocked, its meta carries `times`.
// oakridge's learners list shows `created_at` as a datetime. With the switch on, an instant reads the agency's time
// and the reader's own, on web and native; with it off, or no `times`, it reads as before.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'America/New_York' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
// 23:30Z on 12 Jan 2027: 00:30 on Wednesday the 13th in Paris, 18:30 on Tuesday the 12th in New York
const ROWS = [{ id: '00000000-0000-4000-8000-000000000010', first_name: 'Ana', last_name: 'Learner', level: 'high', mode: 'in_person', status: 'active', created_at: '2027-01-12T23:30:00Z' }];

const SECTION = '00000000-0000-4000-8000-000000000020';
const TRAIL = [{ id: 'e1', at: '2027-01-12T23:30:00Z', action: 'create', by_me: true, cause: 'user', from_state: null, to_state: null, inputs: null }];

async function setUp(page: Page, times: unknown) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
  const col = list.props.columns.find((c: any) => c.field === 'created_at');
  col.format = 'datetime';
  delete col.at; // shown on every size
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...meta(entity), ...(times ? { times } : {}) }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    if (kind === 'history') return json(route, 200, { items: TRAIL, truncated: false });
    if (kind === 'records' && entity === 'report_section' && id === SECTION) return json(route, 200, { id: SECTION, version: 1, status: 'draft', _can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

const PARIS_ON = { zone: 'Europe/Paris', both: true };
const row = (page: Page) => page.getByRole('row').filter({ hasText: 'Learner' }).first();

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: a reader in New York sees the agency's time and their own`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await setUp(page, PARIS_ON);
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await expect(row(page), 'the agency day and time, then the reader\'s own with their weekday').toContainText(/Wed.*13.*12:30.*AM \(Tue 06:30.*PM your time\)/);
  });
}

for (const [label, times] of [['the switch off', { zone: 'Europe/Paris', both: false }], ['no times from the server', null]] as const) {
  test(`web: with ${label}, the reader's time alone, as before`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await setUp(page, times);
    await signIn(page, 't');
    await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await expect(row(page)).toContainText(/Tue.*12.*06:30.*PM/);
    await expect(row(page)).not.toContainText('your time');
  });
}

test('web: the history block gives the reader their own time too (rev8 #109)', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, PARIS_ON);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.report?id=${SECTION}`);
  await page.getByRole('tab', { name: /history/i }).click();
  await expect(page.locator('[data-node="trail"] time').first()).toContainText(/12:30.*AM \(Tue 06:30.*PM your time\)/);
});

// The inbox page runs on the mock answers, where the host asks no meta: its compiled document is given the agency's
// times as the host would, so this holds the inbox block's own call (rev8 #109).
test('web: the inbox gives the reader their own time too (rev8 #109)', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await page.route('**/docs/northwind-care/web-1/en/**/*.json', async (route) => {
    const doc = await (await route.fetch()).json();
    doc.settings = { ...(doc.settings ?? {}), time_zone: 'Europe/Paris', dual_time: true };
    return json(route, 200, doc);
  });
  await page.goto(`${WEB}/?tenant=northwind-care&roles=carer&client=web-1&locale=en#/page.me`);
  await expect(page.locator('[data-node="inbox"] .inbox-when').first()).toContainText('your time');
});
