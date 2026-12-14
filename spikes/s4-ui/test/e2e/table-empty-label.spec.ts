// A records table with no rows shows the page's own empty label (`empty.label`, e.g. "No pairs yet" on a profile)
// when the page gives one, and the generic text only when it does not. Documents are compiled here and served with
// page.route, the records API mocked to answer an empty list.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, empty: unknown) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = (n: any): any => (Array.isArray(n) ? n.map(list).find(Boolean) : n && typeof n === 'object' ? (n.id === 'list' ? n : Object.values(n).map(list).find(Boolean)) : undefined);
  const table = list(files.pages['page.learners']);
  if (empty) table.props.empty = empty;
  else delete table.props.empty;
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
}

test("an empty records table shows the page's own empty label", async ({ page }) => {
  await setUp(page, { label: 'No learners in this agency yet' });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const empty = page.locator('[data-node="list"] [data-empty]');
  await expect(empty, "the table shows the page's own empty label").toHaveText('No learners in this agency yet');
});

test('an empty records table without its own label shows the generic text', async ({ page }) => {
  await setUp(page, null);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  await expect(page.locator('[data-node="list"] [data-empty]'), 'the generic empty text').toHaveText('Nothing here yet');
});
