// G7: count tiles over the period the reader picks. A filter panel on oakridge's learners page targets the active
// tile, which reads its own count query; a preset sends the span as the count's `filter` and the tile shows the new
// count. The remote tile still reads the page's shared data entry and is not narrowed. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PERIOD = { type: 'block', id: 'period', block: 'filter-panel@1', props: { targets: ['kpi_active'], title: 'Period', fields: [{ field: 'created_at', kind: 'presets' }] } };

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const layout = files.pages['page.learners'].layout;
  const tile = layout.children.find((n: any) => n.id === 'kpis').children.find((n: any) => n.id === 'kpi_active');
  delete tile.props.source;
  tile.props.query = 'q.learners.kpis';
  layout.children.unshift(structuredClone(PERIOD));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const d = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    return json(route, 200, d);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const counts: (string | null)[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {}, spans: ['today', 'this_week', 'this_month', 'last_days', 'next_days'] } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') {
      const f = u.searchParams.get('filter');
      counts.push(f);
      // all learners: 12 active, 4 remote; created this week: 3 active, 1 remote
      return json(route, 200, f ? { total: 4, by: { status: { active: 3 }, mode: { remote: 1 } } } : { total: 16, by: { status: { active: 12 }, mode: { remote: 4 } } });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { counts };
}

test('web: a period picked in a filter panel narrows the count tile it targets, and only that tile', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const active = page.locator('[data-node="kpi_active"]');
  const remote = page.locator('[data-node="kpi_remote"]');
  await expect(active).toHaveAttribute('data-value', '12');
  await expect(remote).toContainText('4');
  await page.getByRole('region', { name: 'Period' }).getByRole('button', { name: 'This week' }).click();
  await expect(active, 'G7: the tile counts over the picked period').toHaveAttribute('data-value', '3');
  expect(api.counts.filter(Boolean).map((f) => JSON.parse(f!))).toContainEqual({ field: 'created_at', op: 'relative', span: 'this_week' });
  await expect(remote, 'G7: a tile the panel does not target keeps its count').toContainText('4');
  // pressing the preset again takes it off: the whole count again
  await page.getByRole('region', { name: 'Period' }).getByRole('button', { name: 'This week' }).click();
  await expect(active).toHaveAttribute('data-value', '12');
  expect(errors).toEqual([]);
});

test('native: a period picked in a filter panel narrows the count tile it targets, as on the web', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const api = await setUp(page);
  await signIn(page, 't');
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const active = page.getByTestId('node-kpi_active');
  await expect(active).toContainText('12');
  await page.getByRole('button', { name: 'This week' }).first().click();
  await expect(active, 'G7 native: the tile counts over the picked period').toContainText('3');
  await expect(active).not.toContainText('12');
  expect(api.counts.filter(Boolean).map((f) => JSON.parse(f!))).toContainEqual({ field: 'created_at', op: 'relative', span: 'this_week' });
});
