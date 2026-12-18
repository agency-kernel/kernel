// Size-class theme values (lane KG-PPL, G-THEME-28) in the browser: a theme with `sizes: { compact: {...} }` is read
// from its own theme file at the compact size class only. The card radius differs at 360 px (compact) and 1400 px
// (large); a theme without sizes reads the one file at both. The docs and theme files are the compiler's output.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme, loadTenant, sizesOf, validateTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PHONE_RADIUS = '16px';
const sized = (n: string) => /-(compact|comfortable|spacious)-(compact|medium|expanded|large|xlarge)$/.test(n);

async function openWith(page: Page, sizes: Record<string, Record<string, unknown>> | undefined, width: number, scheme = 'light'): Promise<string[]> {
  const files: any = structuredClone(loadTenant(TENANT));
  if (sizes) files.theme = { ...files.theme, sizes };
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
  // the theme files as the build writes them: one per scheme and density, and one per size the theme sets values for
  const served: string[] = [];
  const known = sizesOf(files.theme, files.packTheme);
  await page.route(`**/theme/${TENANT}/*.json`, (route) => {
    const name = new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', '');
    served.push(name);
    const m = /^(light|dark|high-contrast)-(compact|comfortable|spacious)(?:-(compact|medium|expanded|large|xlarge))?$/.exec(name);
    if (!m) return json(route, 404, {});
    const [, scheme, density, size] = m;
    if (size && !known.includes(size)) return json(route, 404, {});
    return json(route, 200, compileTheme(core.tokens, core.resolver, files.theme, scheme, density, files.packTheme, size));
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await page.setViewportSize({ width, height: 900 });
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en&scheme=${scheme}#/page.learners`);
  await page.locator('.app[data-state="ready"]').waitFor();
  return served;
}

test('a size class with theme values reads its own theme file, with its own card radius', async ({ page }) => {
  const sizes = { compact: { 'radius.card': PHONE_RADIUS } };
  const served = await openWith(page, sizes, 360);
  expect(served.some((n) => sized(n) && n.endsWith('-compact'))).toBe(true);
  expect(await page.locator('.app').evaluate((el) => getComputedStyle(el).getPropertyValue('--radius-card').trim())).toBe(PHONE_RADIUS);
  expect(await page.locator('.app').getAttribute('data-size')).toBe('compact');
});

test('the same theme at a size without values reads the base file, not the phone one', async ({ page }) => {
  const sizes = { compact: { 'radius.card': PHONE_RADIUS } };
  const served = await openWith(page, sizes, 1400);
  expect(served.some(sized), served.join(',')).toBe(false);
  expect(await page.locator('.app').evaluate((el) => getComputedStyle(el).getPropertyValue('--radius-card').trim())).not.toBe(PHONE_RADIUS);
});

test('a theme without sizes reads the one file at the phone width too', async ({ page }) => {
  const served = await openWith(page, undefined, 360);
  expect(served.some(sized), served.join(',')).toBe(false);
});

// G-THEME-31: per-scheme values inside a size class. The phone's dark value is read in dark at the phone size only;
// light at the phone size reads the size value, and dark on a wide screen the base.
const PHONE_DARK_RADIUS = '20px';
const PER_SCHEME = { compact: { 'radius.card': PHONE_RADIUS, schemes: { dark: { 'radius.card': PHONE_DARK_RADIUS } } } };
const radius = (page: Page) => page.locator('.app').evaluate((el) => getComputedStyle(el).getPropertyValue('--radius-card').trim());

test('G-THEME-31 a phone in dark reads the size class\'s dark value', async ({ page }) => {
  const served = await openWith(page, PER_SCHEME, 360, 'dark');
  expect(served.some((n) => n.startsWith('dark-') && n.endsWith('-compact')), served.join(',')).toBe(true);
  expect(await radius(page), 'G-THEME-31: SIZE SCHEME VALUE on the phone in dark').toBe(PHONE_DARK_RADIUS);
});

test('G-THEME-31 a phone in light reads the size value; a wide screen in dark the base', async ({ page }) => {
  await openWith(page, PER_SCHEME, 360, 'light');
  expect(await radius(page)).toBe(PHONE_RADIUS);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  await openWith(page, PER_SCHEME, 1400, 'dark');
  const wide = await radius(page);
  expect(wide).not.toBe(PHONE_DARK_RADIUS);
  expect(wide).not.toBe(PHONE_RADIUS);
});
