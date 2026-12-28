// G-PCW-11: a tile over one of the pack's declared measures, its caption quoting the two counts behind the share, and a
// sum with its decimals. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const tiles = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'kpis').children;
  const of = (id: string, metric: string) => {
    files.tenant.queries[`q.${id}`] = { entity: 'occurrence', kind: 'metric', metric, fields: metric === 'hours_done' ? ['value'] : ['value', 'part', 'whole'] };
    files.cedar.roles.manager.queries.push(`q.${id}`);
    return { query: `q.${id}`, label: id, value: 'value' };
  };
  tiles.find((n: any) => n.id === 'kpi_active').props = { ...of('held', 'sessions_held_share'), format: 'percent', caption: '{part} of {whole} sessions', caption_values: ['part', 'whole'] };
  tiles.find((n: any) => n.id === 'kpi_remote').props = of('hours', 'hours_done');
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
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'metrics') return json(route, 200, id === 'hours_done' ? { id, value: '12.5', by: {} } : { id, value: 0.75, part: 3, whole: 4, by: {} });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

for (const [name, base, node] of [['web', WEB, (p: Page, id: string) => p.locator(`[data-node="${id}"]`)], ['native', NATIVE, (p: Page, id: string) => p.getByTestId(`node-${id}`)]] as const)
  test(`${name}: a tile shows a declared measure and its caption the figures behind it`, async ({ page }) => {
    await page.setViewportSize(name === 'web' ? { width: 1400, height: 900 } : { width: 390, height: 844 });
    await setUp(page);
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    await expect(node(page, 'kpi_active'), 'MEASURE TILE').toContainText('75%');
    await expect(node(page, 'kpi_active'), 'MEASURE CAPTION').toContainText('3 of 4 sessions');
    await expect(node(page, 'kpi_remote'), 'A SUM KEEPS ITS DECIMALS').toContainText('12.5');
  });
