// G-PCL-2 in the browser: with `navigation.tabs.labels: false` the phone's bottom tabs draw icons only, each tab named
// by its label; a nav item's `badge` draws its query's total on the icon like the bell, and the tab's name says it.
// Web and native, at phone size, as a coordinator; the records API is mocked (every list reads a total of 7).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function open(page: Page, base: string, width = 390) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.navigation.tabs = { labels: false };
  files.navigation.items.find((i: any) => i.id === 'reports').badge = { query: 'q.cohorts.list' };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 7, by: {} });
    return json(route, 200, { items: [], total: 7, can: {} });
  });
  await page.setViewportSize({ width, height: 844 });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.home`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCL-2 ${name}: icon-only bottom tabs keep their names, and a badge shows its count on the icon`, async ({ page }) => {
    await open(page, base);
    const nav = page.getByRole('navigation').first();
    await expect(nav.getByRole('link', { name: 'Sessions', exact: true }), `G-PCL-2 ${name}: THE LABEL NAMES THE TAB`).toBeVisible();
    await expect(nav.getByText('Sessions', { exact: true }), `G-PCL-2 ${name}: NO LABEL DRAWN`).toHaveCount(0);
    const badged = nav.getByRole('link', { name: 'Reports, 7', exact: true });
    await expect(badged, `G-PCL-2 ${name}: THE NAME SAYS THE COUNT`).toBeVisible();
    await expect(badged.getByText('7', { exact: true }), `G-PCL-2 ${name}: THE COUNT ON THE ICON`).toBeVisible();
    // drawn whole: the count's right edge, past the icon's box, is the count itself (no ancestor clips it)
    const whole = await badged.getByText('7', { exact: true }).evaluate((el) => {
      const r = el.getBoundingClientRect();
      const hit = document.elementFromPoint(r.right - 2, r.top + r.height / 2);
      return !!hit && (hit === el || el.contains(hit));
    });
    expect(whole, `G-PCL-2 ${name}: THE COUNT IS NOT CLIPPED`).toBe(true);
    // the tab stays a 44 px target with its label gone
    const box = (await nav.getByRole('link', { name: 'Sessions', exact: true }).boundingBox())!;
    expect(box.height).toBeGreaterThanOrEqual(44);
  });

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCL-12 ${name}: in a sidebar the count is a pill at the end of the row, clear of the label`, async ({ page }) => {
    await open(page, base, 1400);
    const badged = page.getByRole('navigation').first().getByRole('link', { name: 'Reports, 7', exact: true });
    await expect(badged).toBeVisible();
    const [row, label, count] = await Promise.all([badged.boundingBox(), badged.getByText('Reports', { exact: true }).boundingBox(), badged.getByText('7', { exact: true }).boundingBox()]);
    expect(count!.x, `G-PCL-12 ${name}: THE COUNT SITS PAST THE LABEL`).toBeGreaterThanOrEqual(label!.x + label!.width);
    expect(count!.x + count!.width, `G-PCL-12 ${name}: AT THE END OF THE ROW`).toBeGreaterThan(row!.x + row!.width - 24);
  });
