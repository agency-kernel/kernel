// A list's own wording of option and state values in the browser (G-PCA-21): oakridge's learner list words `level`
// and `status` its own way through `option_labels`; its cells, its cards, a filter panel targeting it and its filter
// bar show that wording, while what a filter sends is still the value. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: '00000000-0000-4000-8000-00000000a001', last_name: 'Abbot', first_name: 'Ann', level: 'primary', mode: 'remote', status: 'active', created_at: '2026-11-02T09:00:00Z' },
  { id: '00000000-0000-4000-8000-00000000a002', last_name: 'Brook', first_name: 'Ben', level: 'high', mode: 'in_person', status: 'archived', created_at: '2026-11-03T09:00:00Z' },
];
const LABELS = { level: { primary: 'Elementary', high: 'Senior' }, status: { archived: 'Left' } };
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', fields: [{ field: 'level', kind: 'chips' }, { field: 'status', kind: 'chips' }] } };

async function setUp(page: Page, size: { width: number; height: number }) {
  const files: any = structuredClone(loadTenant(TENANT));
  const layout = files.pages['page.learners'].layout;
  layout.children.find((n: any) => n.id === 'list').props.option_labels = LABELS;
  layout.children.unshift(structuredClone(PANEL));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const sz = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: sz as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const filters: (string | null)[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      filters.push(u.searchParams.get('filter'));
      return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await page.setViewportSize(size);
  await signIn(page, 't');
  return { last: () => JSON.parse(filters[filters.length - 1] ?? 'null') };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: the list's cells and the filter panel word level and status the list's way; filters send the values`, async ({ page }) => {
    const api = await setUp(page, { width: 1400, height: 900 });
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    const list = page.locator('[data-node="list"], [data-testid="node-list"]').first();
    await expect(list.getByText('Elementary').first()).toBeVisible();
    await expect(list.getByText('Senior').first()).toBeVisible();
    await expect(list.getByText('Left').first()).toBeVisible();
    await expect(list.getByText('Active').first(), 'a value the map lacks keeps the entity label').toBeVisible();
    const panel = page.getByRole('region', { name: 'Find learners' });
    await panel.getByRole('button', { name: 'Senior' }).click();
    await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['high'] });
    await expect(panel.getByRole('button', { name: 'Left' })).toBeVisible();
  });

test('web: the cards (compact size) word the badge and meta the list\'s way', async ({ page }) => {
  await setUp(page, { width: 390, height: 844 });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const list = page.locator('[data-node="list"]');
  await expect(list.locator('.card').first()).toBeVisible();
  await expect(list.getByText('Elementary').first()).toBeVisible();
  await expect(list.getByText('Left').first()).toBeVisible();
});

test("web: the filter bar words a field's options the list's way and still sends the value", async ({ page }) => {
  const api = await setUp(page, { width: 1400, height: 900 });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const bar = page.locator('form.filter-bar[data-node="filters"]');
  const level = bar.locator('.filter-term[data-field="level"]').first();
  await level.locator('select').first().selectOption('in');
  await expect(level.getByRole('checkbox', { name: 'Senior' }), 'G-PCA-21 THE FILTER BAR WORDS LEVEL THE LIST WAY').toBeVisible();
  await expect(level.getByRole('checkbox', { name: 'Elementary' })).toBeVisible();
  await level.getByRole('checkbox', { name: 'Senior' }).check();
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(() => JSON.stringify(api.last())).toContain('"high"');
});
