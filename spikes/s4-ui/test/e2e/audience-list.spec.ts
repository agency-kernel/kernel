// G108 (web part) and #268, in the browser. The learners page is compiled as usual and its list query asks
// `audience=me&audience_mode=remote` (the blueprint's `list.audience`): the list's request carries both, and the rows
// shown are the server's. The live screen changes are asked with the app's platform: `web` on the web app, `mobile`
// on native (the names the pack's targets and the popups use). Web at 375, 768 and 1440 px, native at 375 px; no
// page wider than the screen.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [{ id: 'l1', first_name: 'Ana', last_name: 'Martin', level: 'middle', mode: 'remote', status: 'active', created_at: '2026-09-01' }];

async function setUp(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  for (const q of Object.values<any>(files.tenant.queries)) if (q.entity === 'learner' && (q.kind ?? 'list') === 'list') q.args = { ...(q.args ?? {}), audience: 'me', audience_mode: 'remote' };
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
  const asked: URL[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    asked.push(u);
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 200, { version: 1, nodes: [], labels: {}, menu: { hidden: [], order: [] } });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: {} });
    // the server answers the rows meant for the reader only when the list asks for them
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, u.searchParams.get('audience') === 'me' ? { items: ROWS, total: 1, can: {} } : { items: [], total: 0, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return asked;
}

const lists = (asked: URL[]) => asked.filter((u) => u.pathname === '/v1/records/learner');
const lives = (asked: URL[]) => asked.filter((u) => u.pathname.startsWith('/v1/screens/') && u.pathname.endsWith('/live'));
const noOverflow = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);

for (const width of [375, 768, 1440] as const)
  test(`audience-list web: at ${width} px the list asks for the reader's rows and the live changes name the web platform`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const asked = await setUp(page, WEB);
    await expect(page.getByText('Martin').first(), 'AUDIENCE: THE READER ROWS SHOW').toBeVisible();
    const l = lists(asked);
    expect(l.length).toBeGreaterThan(0);
    for (const u of l) {
      expect(u.searchParams.get('audience'), 'AUDIENCE: THE LIST ASKS AUDIENCE ME').toBe('me');
      expect(u.searchParams.get('audience_mode'), 'AUDIENCE: THE LIST ASKS THE MODE').toBe('remote');
    }
    expect(lives(asked).length).toBeGreaterThan(0);
    for (const u of lives(asked)) expect(u.searchParams.get('platform'), 'LIVE: WEB NAMES ITS PLATFORM').toBe('web');
    expect(await noOverflow(page)).toBe(true);
  });

test('audience-list native: at 375 px the list asks for the reader rows and the live changes name the mobile platform', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const asked = await setUp(page, NATIVE);
  await expect(page.getByText('Martin').first(), 'AUDIENCE: NATIVE SHOWS THE READER ROWS').toBeVisible();
  for (const u of lists(asked)) expect(u.searchParams.get('audience'), 'AUDIENCE: NATIVE ASKS AUDIENCE ME').toBe('me');
  expect(lives(asked).length).toBeGreaterThan(0);
  for (const u of lives(asked)) expect(u.searchParams.get('platform'), 'LIVE: NATIVE NAMES THE MOBILE PLATFORM').toBe('mobile');
  expect(await noOverflow(page)).toBe(true);
});
