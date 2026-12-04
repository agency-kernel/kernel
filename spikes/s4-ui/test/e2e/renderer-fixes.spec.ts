// Generic renderer bugs the demo pack found (G9, G10, G12), on the oakridge fixture's documents compiled here and
// served with page.route, the records API mocked:
// - G9: leaving a page whose drawer loads a record by route param asked for that record with an empty id;
// - G10: an action's `show_if` was ignored on records table rows and records detail (command, route and call actions);
// - G12: with no route in the address the host asked for `page.home`, which a tenant whose home is another page
//   (`screens.home`) has no document for.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

test.use({ timezoneId: 'Europe/London', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const occ = (id: string, mode: string) => ({ id, title: `Algebra ${id}`, starts_at: '2026-12-01T16:00:00Z', ends_at: '2026-12-01T17:00:00Z', status: 'planned', delivery_mode: mode, kind: 'tutorial', time_zone: 'Europe/London', version: 1, _can: { edit: true, cancel: true, move: true } });
const ROWS = [occ('o1', 'in_person'), occ('o2', 'online')];
/** A draft report section, its form not yet filled. */
const SECTION = { id: 'x1', occurrence_id: 'o1', role: 'tutor', status: 'draft', summary: null, progress: null, subject: null, activities: null, rating_overall: null, version: 1, _can: { edit: true, hand_in: true } };
const patches: any[] = [];

/** Adds `show_if` to every action that runs `command`, anywhere in the page. */
function showIf(node: any, command: string, rule: string): void {
  if (Array.isArray(node)) return node.forEach((n) => showIf(n, command, rule));
  if (!node || typeof node !== 'object') return;
  if (node.command === command && (node.form || node.label)) node.show_if = rule;
  Object.values(node).forEach((v) => showIf(v, command, rule));
}

/** The records detail block of a page. */
function detailOf(node: any): any {
  if (Array.isArray(node)) return node.map(detailOf).find(Boolean);
  if (!node || typeof node !== 'object') return undefined;
  if (node.type === 'block' && node.id === 'detail') return node;
  return Object.values(node).map(detailOf).find(Boolean);
}

async function setUp(page: Page, mutate?: (files: any) => void, roles: string[] = ['coordinator']) {
  const files: any = structuredClone(loadTenant(TENANT));
  mutate?.(files);
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    // docs/<tenant>/<client>/<locale>/<roles>/<route>/<size>.json
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    const locale = parts[parts.length - 2];
    return json(route, 200, compileScreen(bundle, { roles, size: size as any, client, locale, route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    asked.push(u.pathname);
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'history') return json(route, 200, { items: [], truncated: false });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && id && route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      if (!u.searchParams.get('dry_run')) patches.push(body);
      return json(route, 200, u.searchParams.get('dry_run') ? { record: { ...SECTION, ...body } } : { ...SECTION, ...body });
    }
    if (kind === 'records' && id) {
      const r = [...ROWS, SECTION].find((x) => x.id === id);
      return r ? json(route, 200, r) : json(route, 404, { code: 'record.not_found' });
    }
    if (kind === 'records') return json(route, 200, { items: entity === 'occurrence' ? ROWS : [], total: entity === 'occurrence' ? ROWS.length : 0, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { asked };
}
// the records API is mocked: no token needed
const open = (page: Page, hash: string, locale = 'en', role = 'coordinator') => page.goto(`${WEB}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=${locale}${hash}`);

test('G10: an action\'s show_if holds on records rows and on the records detail', async ({ page }) => {
  await setUp(page, (f) => {
    showIf(f.pages['page.sessions'], 'occurrence.move', "row.delivery_mode == 'online'");
    // a link among the detail's actions, with a rule of its own
    detailOf(f.pages['page.sessions']).actions.push({ route: 'page.sessions', args: { edit: 'params.id' }, label: 'Edit online', show_if: "row.delivery_mode == 'online'" });
    // and the detail's module call (`occurrences.edit`, a dialog opened by route), with one too
    detailOf(f.pages['page.sessions']).actions.find((a: any) => a.call === 'occurrences.edit').show_if = "row.delivery_mode == 'online'";
  });
  await open(page, '#/page.sessions');
  const list = page.locator('[data-node="list"]');
  // the rows first: a count of 0 would hold before they load
  await expect(list.locator('[data-row="o1"]')).toHaveCount(1);
  await expect(list.locator('[data-row="o1"] [data-command="occurrence.move"]')).toHaveCount(0);
  await expect(list.locator('[data-row="o1"] [data-command="occurrence.cancel"]')).toHaveCount(1);
  await expect(list.locator('[data-row="o2"] [data-command="occurrence.move"]')).toHaveCount(1);
  for (const [id, moves] of [['o1', 0], ['o2', 1]] as const) {
    await open(page, `#/page.sessions?id=${id}`);
    const detail = page.locator('[data-node="detail"]');
    await expect(detail).toHaveAttribute('data-record', id);
    await expect(detail.locator('[data-command="occurrence.cancel"]')).toHaveCount(1);
    await expect(detail.locator('[data-command="occurrence.move"]')).toHaveCount(moves);
    await expect(detail.getByRole('link', { name: 'Edit online' })).toHaveCount(moves);
    await expect(detail.locator('[data-call="occurrences.edit"]'), 'G10: a call action on the detail follows its show_if').toHaveCount(moves);
  }
});

test('G9: leaving a page that reads a record by route param asks for no record with an empty id', async ({ page }) => {
  const { asked } = await setUp(page);
  for (const from of ['page.report?id=r1', 'page.report?id=r1&write=x1', 'page.sessions?id=o1', 'page.sessions?cancel=o1']) {
    await open(page, `#/${from}`);
    await page.locator('.app[data-state="ready"]').waitFor();
    await page.waitForTimeout(300);
    // another page: the old document renders once with the new address's parameters before the new one arrives
    await page.evaluate(() => (location.hash = '#/page.calendar'));
    await expect(page.locator('.app')).toHaveAttribute('data-page', 'page.calendar');
    await page.waitForTimeout(400);
  }
  expect(asked.filter((p) => p.endsWith('/'))).toEqual([]);
});

test('G12: with no route in the address the app opens the tenant\'s home', async ({ page }) => {
  await setUp(page);
  await open(page, '');
  await page.locator('.app[data-state="ready"]').waitFor();
  // oakridge's screens.home is page.learners: its nav item is current
  await expect(page.locator('.app')).toHaveAttribute('data-page', 'page.learners');
  await expect(page.getByRole('link', { name: 'Learners' })).toHaveAttribute('aria-current', 'page');
});

test('G14, G15: several options are ticked and sent as a list; a 1–5 rating is a scale sent as a number', async ({ page }) => {
  await setUp(page);
  patches.length = 0;
  await open(page, '#/page.report?id=x1&write=x1');
  const write = page.getByRole('dialog', { name: 'Write the report' });
  const activities = write.getByRole('group', { name: 'Activities', exact: true });
  await expect(activities.getByRole('checkbox')).toHaveCount(6);
  await activities.getByLabel('discussion', { exact: true }).check();
  await activities.getByLabel('reading', { exact: true }).check();
  const overall = write.getByRole('group', { name: 'Overall', exact: true });
  await expect(overall.getByRole('radio')).toHaveCount(5);
  await overall.getByLabel('4', { exact: true }).check();
  await write.getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => patches.length).toBe(1);
  // the options' order, whatever the order ticked; the rating a number
  expect([patches[0].activities, patches[0].rating_overall]).toEqual([['reading', 'discussion'], 4]);
});

test.describe('G19: a reader in New York', () => {
  test.use({ timezoneId: 'America/New_York' });
  test('sees each session at its wall time in its own zone, in the list and the detail', async ({ page }) => {
    await setUp(page);
    await open(page, '#/page.sessions?id=o1');
    // 16:00 UTC is 16:00 in London (the session's zone), 11:00 in New York
    const row = page.locator('[data-node="list"] [data-row="o1"]');
    await expect(row).toContainText('04:00');
    await expect(row).not.toContainText('11:00');
    const detail = page.locator('[data-node="detail"]');
    await expect(detail).toContainText('04:00');
    await expect(detail).not.toContainText('11:00');
  });
});

test('a ref-picker without a placeholder of its own names its field, in the reader\'s language', async ({ page }) => {
  // the create form is a manager's
  await setUp(page, undefined, ['manager']);
  for (const [locale, prefix] of [['en', 'Search: '], ['fr', 'Rechercher : ']] as const) {
    await open(page, '#/page.learners?new=1', locale, 'manager');
    const picker = page.locator('[data-node="new_form"] .ref-picker input');
    await expect(picker).toHaveCount(1);
    // the label settles once the entity's metadata has loaded: the placeholder names the same label
    const label = page.locator(`label[for="${await picker.getAttribute('id')}"]`);
    await expect.poll(async () => (await picker.getAttribute('placeholder')) === `${prefix}${(await label.innerText()).replace(/\s*\*$/, '').trim()}`).toBe(true);
    await expect(picker).toHaveAttribute('placeholder', /^[^{}]+$/);
  }
});
