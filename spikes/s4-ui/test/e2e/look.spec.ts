// The Modern look drawn (ds-foundations), on web and the native renderer: the main button in the text colour, the page on
// a rounded sheet, to the edges on a phone. The classic look keeps the agency's colour and one flat page.
import { test, expect, type Page } from '@playwright/test';
import { compileTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { NATIVE, open, url, WEB } from './util';

const AT = { tenant: 'brightpath', roles: 'planner', route: 'page.home' };
const SIZES = ['compact', 'medium', 'expanded', 'large', 'xlarge'];
const value = (look: string, size?: string) => compileTheme(core.tokens, core.resolver, { look, brand: { color: '#0f766e' } }, 'light', 'comfortable', undefined, size);

async function draw(page: Page, base: string, look: string, width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.route('**/docs/brightpath/**/*.json', async (route) => {
    const r = await route.fetch();
    const j = await r.json();
    if (j.theme) j.theme.sizes = look === 'modern' ? SIZES : [];
    await route.fulfill({ response: r, json: j });
  });
  await page.route('**/theme/brightpath/*-*.json', (route) => {
    const m = /(light|dark|high-contrast)-([a-z]+)(?:-([a-z]+))?\.json/.exec(route.request().url());
    return m ? route.fulfill({ json: value(look, m[3]) }) : route.fallback();
  });
  await open(page, url(base, AT, 'web-1'), base === NATIVE);
}

/** The fills of the visible buttons, and the corners of the tall boxes: a card has its own, only the sheet has 20px. */
const drawn = (page: Page) =>
  page.evaluate(() => {
    const all = [...document.querySelectorAll<HTMLElement>('body *')].filter((e) => e.checkVisibility());
    return {
      buttons: all.filter((e) => e.matches('button, a, [role="button"], [role="link"]')).map((e) => getComputedStyle(e).backgroundColor),
      sheets: all.filter((e) => e.clientHeight > 500 && getComputedStyle(e).borderTopLeftRadius !== '0px').map((e) => getComputedStyle(e).borderTopLeftRadius),
    };
  });
const rgb = (hex: string) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(', ')})`;

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${kind}: Modern draws its main button and its sheet; classic keeps the agency's colour and a flat page`, async ({ browser }) => {
    const at = async (look: string, width: number) => {
      const page = await (await browser.newContext({ serviceWorkers: 'block' })).newPage();
      await draw(page, base, look, width);
      const d = await drawn(page);
      await page.context().close();
      return d;
    };
    const [now, was, phone] = [await at('modern', 1400), await at('classic', 1400), await at('modern', 390)];
    expect(now.buttons, 'THE MAIN BUTTON FOLLOWS THE LOOK').toContain(rgb(value('modern')['button.primary.background']));
    expect(was.buttons, 'classic').toContain(rgb(value('classic')['color.brand.primary']));
    expect(now.sheets, 'THE SHEET FOLLOWS THE LOOK').toContain('20px');
    expect(was.sheets, 'classic: one flat page').not.toContain('20px');
    expect(phone.sheets, 'TO THE EDGES ON A PHONE').not.toContain('20px');
  });
