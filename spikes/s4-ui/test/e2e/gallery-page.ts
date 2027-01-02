// Opens a page of the gallery (test/gallery.ts) in the browser, in a look, with its made-up rows.
import { expect, type Locator, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { GALLERY, galleryAnswer, galleryFiles, type LOOKS, NOW, PAGES } from '../gallery';
import { signIn } from '../sign-in';

const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
type Opts = { look: (typeof LOOKS)[number]; at?: string; width?: number; scheme?: string; color?: string; popup?: object; prefs?: Record<string, string | null>; /** Changes the made-up files before they are built. */ change?: (files: any) => void };

export async function open(page: Page, base: string, { look, at = PAGES[0], width = 1400, scheme = 'light', color, popup, prefs, change }: Opts) {
  const files = galleryFiles(look, color);
  if (popup) files.navigation.popups = true;
  change?.(files);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const wrong: string[] = [];
  page.on('pageerror', (e) => wrong.push(e.message));
  await page.setViewportSize({ width, height: 900 });
  await page.clock.setFixedTime(new Date(NOW));
  await page.route(`**/docs/${GALLERY}/web-1/en/**/*.json`, (route) => {
    const [size, id] = new URL(route.request().url()).pathname.split('/').reverse();
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size.replace('.json', '') as any, client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: id }).doc);
  });
  await page.route(`**/data/${GALLERY}.json`, (route) => json(route, 200, { tenant: GALLERY, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries }));
  await page.route(`**/theme/${GALLERY}/*-*.json`, (route) => {
    const [, s, density, size] = /(light|dark|high-contrast)-([a-z]+)(?:-([a-z]+))?\.json/.exec(route.request().url())!;
    return json(route, 200, compileTheme(core.tokens, core.resolver, files.theme, s, density, files.packTheme, size));
  });
  await page.route('**/v1/**', (route) => {
    if (prefs && route.request().url().endsWith('/v1/me/prefs')) {
      if (route.request().method() === 'PUT') Object.assign(prefs, route.request().postDataJSON());
      return json(route, 200, Object.fromEntries(Object.entries(prefs).filter(([, v]) => v !== null)));
    }
    if (route.request().url().includes('/v1/popups/')) return json(route, 200, { popup: popup ?? null, banners: [] });
    const a = galleryAnswer(route.request().method(), route.request().url());
    return json(route, a.status, a.body);
  });
  await page.goto('about:blank'); // the same address again would only move the hash, and keep the look it had
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${GALLERY}&roles=manager&client=web-1&locale=en&scheme=${scheme}#/${at}`);
  await expect(page.locator('[data-node], [data-testid^="node-"]').first()).toBeVisible();
  await page.waitForLoadState('networkidle');
  return wrong;
}

export const css = (l: Locator, p: string) => l.evaluate((e, k) => getComputedStyle(e).getPropertyValue(k), p);
