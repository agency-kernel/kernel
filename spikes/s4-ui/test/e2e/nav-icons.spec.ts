// G-UX-6: the shell draws each menu and tab-bar item with its registry icon (the nav item's `icon`, an icon registry
// name), as an SVG in the link's colour, on web and native, in the sidebar and in the phone's bottom tabs; the "more"
// button draws `more-horizontal`. No emoji glyph is left in the navigation. The records API is mocked (no rows).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
/** Pictographic characters (the emoji the nav drew before the registry, and the old "more" glyph). */
const EMOJI = /[\p{Extended_Pictographic}\u22EF\u2022]/u;

/** Opens the home page as a manager; returns the nav items of each compiled size, by size. */
async function open(page: Page, base: string): Promise<Record<string, { icon: string; label: string }[]>> {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  const items: Record<string, { icon: string; label: string }[]> = {};
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    items[size] = [...(doc.nav?.items ?? [])];
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.home`);
  return items;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const [where, viewport] of [['sidebar', { width: 1280, height: 800 }], ['phone tabs', { width: 390, height: 844 }]] as const)
    test(`G-UX-6 ${name} ${where}: every nav item draws its registry icon, no emoji`, async ({ page }) => {
      await page.setViewportSize(viewport);
      const items = await open(page, base);
      const nav = page.getByRole('navigation').first();
      await expect(nav).toBeVisible();
      const shown = Object.values(items).at(-1) ?? [];
      const links = nav.getByRole('link');
      await expect(links.first()).toBeVisible();
      const count = await links.count();
      expect(count, 'the nav shows items').toBeGreaterThan(0);
      for (let i = 0; i < count; i++) {
        const link = links.nth(i);
        const label = ((await link.textContent()) ?? '').trim();
        const it = shown.find((x) => label.includes(x.label));
        expect(it, `a nav item for "${label}"`).toBeTruthy();
        const icon = name === 'web' ? link.locator(`svg[data-icon="${it!.icon}"]`) : link.getByTestId(`nav-icon-${it!.icon}`).locator('svg');
        await expect(icon, `G-UX-6 ${name}: NAV ICON drawn for ${it!.icon}`).toHaveCount(1);
        expect(label, `G-UX-6 ${name}: no emoji in "${label}"`).not.toMatch(EMOJI);
      }
      expect((await nav.textContent()) ?? '', `G-UX-6 ${name}: no emoji left in the navigation`).not.toMatch(EMOJI);
    });
