// G-PCL-24 (k-toolbar-phone-width): on a phone the compact list toolbar keeps the search box and its icon buttons on
// one row: the search box shrinks first, down to a floor it still types in. Wider toolbars are unchanged. Web only:
// the native toolbar stacks its controls and draws no icon buttons. Oakridge's learner list, the records API mocked,
// its toolbar compact with every icon it can hold (filters, the view toggle, export).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      n.props.toolbar = 'compact';
      n.props.view_toggle = true;
      if (!n.props.filters?.length) n.props.filters = [{ field: 'mode' }];
      n.props.export = n.props.export ?? {};
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [{ id: 'p1', first_name: 'Ada', last_name: 'Example', can: {} }], total: 1, can: { create: true } });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

// the toolbar's controls: each one's box, the create link apart (a text link that may take its own row)
const controls = (page: Page) =>
  page.locator('[data-node="list"] [role="toolbar"]').first().evaluate((bar) =>
    [...bar.children].map((el) => {
      const r = el.getBoundingClientRect();
      return { tag: el.tagName, create: el.hasAttribute('data-create'), top: Math.round(r.top), bottom: Math.round(r.bottom), left: r.left, right: r.right, w: r.width };
    }),
  );
const overflow = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

for (const width of [320, 360, 390, 414])
  test(`G-PCL-24 web ${width}: THE PHONE TOOLBAR KEEPS SEARCH AND ITS ICONS ON ONE ROW`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await setUp(page);
    const search = page.locator('[data-node="list"] [role="toolbar"] input[type=search]').first();
    await expect(search).toBeVisible();
    await expect(page.locator('[data-node="list"] .filters-toggle').first()).toBeVisible();
    const c = (await controls(page)).filter((x) => !x.create);
    expect(c.length, 'search, filters, the view toggle and export').toBeGreaterThanOrEqual(4);
    const top = c[0].top;
    expect(c.map((x) => x.top), `G-PCL-24 web ${width}: THE PHONE TOOLBAR KEEPS SEARCH AND ITS ICONS ON ONE ROW`).toEqual(c.map(() => top));
    // the search box shrank but still takes words: at least 6 characters' room
    expect(c[0].w, `G-PCL-24 web ${width}: THE SEARCH BOX KEEPS ROOM TO TYPE`).toBeGreaterThanOrEqual(88);
    await search.fill('Ada');
    await expect(search).toHaveValue('Ada');
    // reached in order from the keyboard: the search box, then the icons
    await search.focus();
    await page.keyboard.press('Tab');
    await expect(page.locator('[data-node="list"] .filters-toggle').first()).toBeFocused();
    expect(await overflow(page), `G-PCL-24 web ${width}: NO SIDEWAYS SCROLL`).toBeLessThanOrEqual(0);
  });

for (const width of [768, 1440])
  test(`G-PCL-24 web ${width}: A WIDE TOOLBAR KEEPS ITS SEARCH BOX`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page);
    const search = page.locator('[data-node="list"] [role="toolbar"] input[type=search]').first();
    await expect(search).toBeVisible();
    const w = await search.evaluate((el) => el.getBoundingClientRect().width);
    expect(w, `G-PCL-24 web ${width}: A WIDE TOOLBAR KEEPS ITS SEARCH BOX`).toBeGreaterThanOrEqual(192);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
