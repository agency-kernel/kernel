// Tile tokens (lane KG-PPL, G-THEME-26) in the browser: a tile with an icon draws it in the flow by default and in
// the tile's top right corner with `tile.icon.placement: top-end`; the tile's radius, padding and value size follow
// their tokens. The first KPI tile of oakridge's learners page gets an icon; the theme file is compiled with the
// tokens in the tenant overlay; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme, loadTenant, validateTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function openWith(page: Page, set: Record<string, string>) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children[0].children[0].props.icon = 'user';
  files.theme = { ...files.theme, set: { ...(files.theme?.set ?? {}), ...set } };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  expect(validateTheme(core.tokens, core.resolver, files.theme, files.packTheme)).toEqual([]);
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
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en&scheme=light#/page.learners`);
  const tile = page.locator('[data-node="kpi_active"]');
  await expect(tile.locator('svg.icon')).toHaveCount(1);
  return tile;
}
const corner = async (tile: ReturnType<Page['locator']>) => {
  const [t, i] = await Promise.all([tile.boundingBox(), tile.locator('svg.icon').boundingBox()]);
  return { right: t!.x + t!.width - (i!.x + i!.width), top: i!.y - t!.y, left: i!.x - t!.x };
};

test('the icon sits at the start by default', async ({ page }) => {
  const tile = await openWith(page, {});
  expect(await tile.getAttribute('data-icon-placement')).toBe('start');
  expect((await corner(tile)).right, 'in the flow, not at the right edge').toBeGreaterThan(60);
});

test('tile.icon.placement top-end puts the icon in the top right corner', async ({ page }) => {
  const tile = await openWith(page, { 'tile.icon.placement': 'top-end' });
  expect(await tile.getAttribute('data-icon-placement')).toBe('top-end');
  const end = await corner(tile);
  expect(end.right, 'right edge').toBeLessThan(40);
  expect(end.top, 'top edge').toBeLessThan(40);
});

test('the tile radius, padding and value size follow the tokens', async ({ page }) => {
  const set = { 'tile.radius': '{radius.lg}', 'tile.padding': '{space.6}', 'tile.value.size': '32px' };
  const tile = await openWith(page, set);
  // the tenant's own density scales the aliased lengths: the expected values are the compiled theme's
  const files: any = loadTenant(TENANT);
  const t = compileTheme(core.tokens, core.resolver, { ...files.theme, set }, 'light', files.theme.defaults.density, files.packTheme);
  const css = await tile.evaluate((el) => {
    const s = getComputedStyle(el);
    return { radius: s.borderTopLeftRadius, padding: s.paddingTop, value: getComputedStyle(el.querySelector('.tile-value')!).fontSize };
  });
  expect(css).toEqual({ radius: t['tile.radius'], padding: t['tile.padding'], value: '32px' });
  expect(t['tile.radius']).not.toBe(compileTheme(core.tokens, core.resolver, files.theme, 'light', files.theme.defaults.density, files.packTheme)['tile.radius']);
});

const labelAbove = async (tile: ReturnType<Page['locator']>) => {
  const [l, v] = await Promise.all([tile.locator('.tile-label').boundingBox(), tile.locator('.tile-value').boundingBox()]);
  return l!.y + l!.height <= v!.y + 1;
};

test('G-PCL-9: tile.label.placement before draws the label above the value', async ({ page }) => {
  const tile = await openWith(page, { 'tile.label.placement': 'before' });
  expect(await tile.getAttribute('data-label-placement')).toBe('before');
  expect(await labelAbove(tile)).toBe(true);
});

test('G-PCL-9: by default the label stays under the value', async ({ page }) => {
  const tile = await openWith(page, {});
  expect(await tile.getAttribute('data-label-placement')).toBe('after');
  expect(await labelAbove(tile)).toBe(false);
});

// The mock-API tile (brightpath: tenant api mock, a tile on a query of the mock data) reads the same token.
async function brightpathWith(page: Page, set: Record<string, string>) {
  const files: any = loadTenant('brightpath');
  const theme = { ...files.theme, set: { ...(files.theme?.set ?? {}), ...set } };
  await page.route('**/theme/brightpath/*.json', (route) => {
    const m = /^(light|dark|high-contrast)-(compact|comfortable|spacious)$/.exec(new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', ''));
    return m ? json(route, 200, compileTheme(core.tokens, core.resolver, theme, m[1], m[2], files.packTheme)) : route.fallback();
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=brightpath&roles=planner&client=web-1&locale=en#/page.planning`);
  const tile = page.locator('[data-node="kpis"]');
  await expect(tile.locator('.tile-value')).toBeVisible();
  return tile;
}

test('G-PCL-9: the mock-API web tile draws its label above the value with before', async ({ page }) => {
  const tile = await brightpathWith(page, { 'tile.label.placement': 'before' });
  expect(await tile.getAttribute('data-label-placement')).toBe('before');
  expect(await labelAbove(tile)).toBe(true);
});

test('G-PCL-9: the mock-API web tile keeps its label under the value by default', async ({ page }) => {
  const tile = await brightpathWith(page, {});
  expect(await labelAbove(tile)).toBe(false);
});
