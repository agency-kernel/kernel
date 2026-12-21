// A region's section title in the browser (G-PCL-10): oakridge's KPI row sits in a region titled with an icon and the
// learner list's total; web and native draw the label with the count, and the web title reads the section-title
// tokens. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, set: Record<string, string> = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const root = files.pages['page.learners'].layout;
  const grid = root.children.shift();
  root.children.unshift({ type: 'region', id: 'kpi_section', label: 'Key figures', title: { icon: 'users', count: { query: 'q.learners.list' } }, children: [grid] });
  files.theme = { ...files.theme, set: { ...(files.theme?.set ?? {}), ...set } };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/theme/${TENANT}/*.json`, (route) => {
    const m = /^(light|dark|high-contrast)-(compact|comfortable|spacious)$/.exec(new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', ''));
    return m ? json(route, 200, compileTheme(core.tokens, core.resolver, files.theme, m[1], m[2], files.packTheme)) : json(route, 404, {});
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 3, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: [], total: 27, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  await signIn(page, 't');
}

test('web: the region draws its label as a section title with its icon and the query total, in the section-title tokens', async ({ page }) => {
  await setUp(page, { 'section.title.background': '#fff4ec', 'section.title.stripe': '#e65a1a', 'section.title.transform': 'uppercase' });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const title = page.getByRole('heading', { name: /Key figures/ });
  await expect(title).toBeVisible();
  await expect(title.locator('svg.icon')).toHaveCount(1);
  await expect(title.locator('.section-count')).toHaveText('27');
  const look = await title.evaluate((el) => { const s = getComputedStyle(el); return { bg: s.backgroundColor, stripe: s.borderInlineStartColor, tr: s.textTransform }; });
  expect(look).toEqual({ bg: 'rgb(255, 244, 236)', stripe: 'rgb(230, 90, 26)', tr: 'uppercase' });
});

test('native: the region draws its section title with the query total', async ({ page }) => {
  await setUp(page);
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const title = page.getByRole('heading', { name: 'Key figures' });
  await expect(title).toBeVisible();
  await expect(page.getByText('27', { exact: true })).toBeVisible();
});
