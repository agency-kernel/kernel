// Icon sets (lane KV) in the browser: a tenant theme with `icons.set: outline` draws every registry icon on the page
// from the outline set (512 box, the set's own shapes), a name the set lacks from the default set, and a theme
// without the key (or with a set the build does not know) draws exactly as before. A chooser with three icons is
// added to oakridge's learners page; the theme file is compiled with `icons.set` in the tenant overlay.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme, loadTenant, validateTheme } from '@s4/compiler';
import { ICON_SET_NAMES } from '@s4/runtime';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CHOOSER = {
  type: 'block',
  id: 'create',
  block: 'chooser@1',
  props: {
    title: 'What to create',
    options: [
      { id: 'learner', label: 'A learner', icon: 'user', command: 'learner.create' },
      { id: 'group', label: 'A group', icon: 'door', route: 'page.cohorts' },
    ],
  },
};

async function openWith(page: Page, set: string | undefined) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(CHOOSER));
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
  // The theme as the build compiles it, with `icons.set` in the tenant overlay (a declared core token). A set this
  // build does not know cannot pass the validator, so that case is a newer server's theme: the key added as served.
  await page.route(`**/theme/${TENANT}/*.json`, async (route) => {
    const [scheme, density] = new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', '').split('-');
    const known = set === undefined || ICON_SET_NAMES.includes(set);
    const overlay = { ...(files.theme ?? {}), set: { ...(files.theme?.set ?? {}), ...(known && set !== undefined ? { 'icons.set': set } : {}) } };
    expect(validateTheme(core.tokens, core.resolver, overlay, files.packTheme)).toEqual([]);
    const theme = compileTheme(core.tokens, core.resolver, overlay, scheme, density, files.packTheme);
    return json(route, 200, known ? theme : { ...theme, 'icons.set': set });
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
  const errs: string[] = [];
  page.on('pageerror', (e) => errs.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errs.push(m.text()));
  await page.setViewportSize({ width: 1000, height: 900 });
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const c = page.getByRole('region', { name: 'What to create' });
  await expect(c.locator('svg[data-icon]')).toHaveCount(2);
  return { c, errs };
}

const attrs = (page: Page, sel: string) =>
  page.locator(sel).evaluate((el) => Object.fromEntries([...el.attributes].map((a) => [a.name, a.value])));

test('web: icons.set outline draws the outline shapes; a name the set lacks draws from the default set', async ({ page }) => {
  const { c, errs } = await openWith(page, 'outline');
  const user = c.locator('svg[data-icon="user"]');
  await expect(user).toHaveAttribute('data-icon-set', 'outline');
  await expect(user).toHaveAttribute('viewBox', '0 0 512 512');
  await expect(user).toHaveAttribute('fill', 'currentColor');
  await expect(user.locator('path[stroke-width="32"]').first()).toHaveCount(1);
  const door = c.locator('svg[data-icon="door"]');
  await expect(door).not.toHaveAttribute('data-icon-set');
  await expect(door).toHaveAttribute('viewBox', '0 0 24 24');
  expect(errs).toEqual([]);
});

test('web: no icons.set, or a set the build does not know, draws exactly as before', async ({ page, browser }) => {
  const { c, errs } = await openWith(page, undefined);
  const before = await attrs(page, '[data-option="learner"] svg[data-icon="user"]');
  expect(before).toEqual({ class: 'icon', 'data-icon': 'user', viewBox: '0 0 24 24', width: '1em', height: '1em', fill: 'none', stroke: 'currentColor', 'stroke-width': '2', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true', focusable: 'false' });
  const html = await c.locator('svg[data-icon="user"]').evaluate((el) => el.outerHTML);
  const other = await browser.newPage();
  const o = await openWith(other, 'sparkly');
  expect(await o.c.locator('svg[data-icon="user"]').evaluate((el) => el.outerHTML)).toBe(html);
  expect([...errs, ...o.errs]).toEqual([]);
  await other.close();
});
