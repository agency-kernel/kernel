// G-PCC-PW8 (#185 NIT 1): a page's tabs node with `variant: scroll` itself, no `at` override, is drawn as a strip that
// scrolls sideways at every size, on web and native. oakridge's sessions page gets a strip of 12 tabs, too wide for
// the screen at compact and expanded, documents compiled here and served with page.route, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const TABS = Array.from({ length: 12 }, (_, i) => ({ id: `t${i}`, label: `A long tab label ${i + 1}`, children: [{ type: 'block', id: `n${i}`, block: 'notice@1', props: { label: `Tab body ${i + 1}` } }] }));

async function open(page: Page, base: string, variant: 'scroll' | undefined, width: number) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.sessions'].layout.children.unshift({ type: 'tabs', id: 'tv', tabs: TABS, ...(variant ? { variant } : {}) });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) =>
    json(route, 200, { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries }),
  );
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.setViewportSize({ width, height: 900 });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.sessions`);
  const strip = page.getByRole('tablist').filter({ has: page.getByRole('tab', { name: 'A long tab label 1', exact: true }) });
  await expect(strip).toBeVisible();
  return strip;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const [size, width] of [['compact', 390], ['expanded', 1400]] as const) {
    test(`G-PCC-PW8 ${name} ${size}: a tabs node's own variant scroll draws a strip that scrolls sideways`, async ({ page }) => {
      const strip = await open(page, base, 'scroll', width);
      const box = await strip.evaluate((el) => ({ overflow: getComputedStyle(el).overflowX, scroll: el.scrollWidth, client: el.clientWidth }));
      expect(['auto', 'scroll'], `G-PCC-PW8 ${name} ${size}: THE NODE'S VARIANT SCROLLS THE STRIP`).toContain(box.overflow);
      expect(box.scroll, 'the 12 tabs are wider than the strip').toBeGreaterThan(box.client);
      // the last tab is reached by scrolling the strip, not the page
      const last = page.getByRole('tab', { name: 'A long tab label 12', exact: true });
      await last.scrollIntoViewIfNeeded();
      expect(await strip.evaluate((el) => el.scrollLeft), 'the strip itself scrolled').toBeGreaterThan(0);
      const doc = await page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));
      expect(doc.scroll, 'no horizontal scroll on the page').toBeLessThanOrEqual(doc.client);
    });
  }

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCC-PW8 ${name}: without a variant the strip does not scroll`, async ({ page }) => {
    const strip = await open(page, base, undefined, 1400);
    expect(await strip.evaluate((el) => getComputedStyle(el).overflowX)).toBe('visible');
  });
