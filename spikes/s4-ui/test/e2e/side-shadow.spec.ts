// A theme's shadow of the side panel (nav.sidebar.shadow, G-THEME-25) falls on the page beside it, on web and the native
// renderer: read from the pixels as drawn, since a style says nothing of what covers it.
import { expect, test, type Page } from '@playwright/test';
import { compileTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { NATIVE, open, url, WEB } from './util';

const SHADOW = '8px 0px 24px 0px rgba(0, 0, 0, 0.6)';

/** The light (of 255) of one pixel of the page. */
async function light(page: Page, x: number, y: number) {
  const png = (await page.screenshot({ clip: { x, y, width: 1, height: 1 }, animations: 'disabled' })).toString('base64');
  return page.evaluate(async (b) => {
    const img = Object.assign(new Image(), { src: `data:image/png;base64,${b}` });
    await img.decode();
    const pen = document.createElement('canvas').getContext('2d')!;
    pen.drawImage(img, 0, 0);
    return Math.min(...pen.getImageData(0, 0, 1, 1).data.slice(0, 3));
  }, png);
}

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${kind}: the side panel's shadow falls on the page beside it`, async ({ browser }) => {
    const beside = async (set: Record<string, string>) => {
      const page = await (await browser.newContext({ serviceWorkers: 'block', viewport: { width: 1400, height: 900 } })).newPage();
      const json = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
      await page.route('**/theme/brightpath/*-*.json', (route) => route.fulfill({ json }));
      await open(page, url(base, { tenant: 'brightpath', roles: 'planner', route: 'page.home' }, 'web-1'), kind === 'native');
      const nav = (await page.locator('nav, [role="navigation"]').first().boundingBox())!;
      const l = await light(page, Math.ceil(nav.x + nav.width) + 2, 600);
      await page.context().close();
      return l;
    };
    const [plain, shadow] = [await beside({}), await beside({ 'nav.sidebar.shadow': SHADOW })];
    expect(plain - shadow, `THE SHADOW IS SEEN on ${kind}`).toBeGreaterThan(50);
  });
