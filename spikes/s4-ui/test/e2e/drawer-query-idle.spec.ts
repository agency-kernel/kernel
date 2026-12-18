// G9: a page data entry that only a drawer reads waits for the drawer. oakridge's learners page gets an entry that
// lists the org units under the open record (`f.parent_id: params.id`; nothing else on the page lists org units while
// its drawers are closed) and a block in the record drawer that reads it.
// While the drawer is closed (no `id` in the route) the entry sends no request; opened, it sends one with the id.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** Opens the learners page at `hash` and returns the drawer entry's requests (org-unit lists: their `f.parent_id`, or
 *  `(none)` when sent without it). */
async function open(page: Page, base: string, hash: string): Promise<string[]> {
  const files: any = structuredClone(loadTenant(TENANT));
  const p = files.pages['page.learners'];
  p.data = { ...(p.data ?? {}), units: { query: 'q.org_units.list', args: { 'f.parent_id': 'params.id' } } };
  const record = p.layout.children.find((n: any) => n.id === 'record');
  record.children.push({ type: 'block', id: 'units_count', block: 'tile@1', props: { source: 'units', label: 'Units under it', value: 'id' } });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  const sent: string[] = [];
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'org_unit' && id === undefined) sent.push(u.searchParams.get('f.parent_id') ?? '(none)');
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/${hash}`);
  return sent;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G9 ${name}: a closed drawer's data entry sends no request`, async ({ page }) => {
    const sent = await open(page, base, 'page.learners');
    await expect(page.getByText('Units under it')).toHaveCount(0);
    // the page has loaded (its list asked for learners) before the count is read
    await expect(page.locator('[data-node="list"], [data-testid="node-list"]').first()).toBeVisible();
    await page.waitForTimeout(500);
    expect(sent, `G9 ${name}: CLOSED DRAWER SENDS NO QUERY`).toEqual([]);
  });

  test(`G9 ${name}: the opened drawer's data entry is fetched with its argument`, async ({ page }) => {
    const sent = await open(page, base, 'page.learners?id=l-1');
    await expect.poll(() => sent, { message: `G9 ${name}: the open drawer fetches its entry` }).toContain('l-1');
  });
}
