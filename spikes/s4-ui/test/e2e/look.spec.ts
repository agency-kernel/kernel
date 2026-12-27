// The parts of the page a theme can give a shape of their own (ds-foundations), on web and the native renderer: the main
// button's fill and the sheet the page sits on, per size class. Without values it is the brand's button on a flat page.
import { test, expect, type Page } from '@playwright/test';
import { compileTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { NATIVE, open, url, WEB } from './util';

const AT = { tenant: 'brightpath', roles: 'planner', route: 'page.home' };
const SIZES = ['compact', 'medium', 'expanded', 'large', 'xlarge'];
const SET = { 'button.primary.background': '#0c0806', 'button.primary.hover': '#0c0806', 'button.primary.active': '#0c0806', 'sheet.radius': '20px', 'sheet.margin': '12px' };
const LOOKS: Record<string, any> = { shaped: { set: SET, sizes: { compact: { 'sheet.radius': '0px', 'sheet.margin': '0px' } } }, plain: {} };
const value = (look: string, size?: string) => compileTheme(core.tokens, core.resolver, LOOKS[look], 'light', 'comfortable', undefined, size);

async function draw(page: Page, base: string, look: string, width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.route('**/docs/brightpath/**/*.json', async (route) => {
    const r = await route.fetch();
    const j = await r.json();
    if (j.theme) j.theme.sizes = look === 'shaped' ? SIZES : [];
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
  test(`${kind}: a theme gives the main button and the sheet their values; without them the brand's colour and a flat page`, async ({ browser }) => {
    const at = async (look: string, width: number) => {
      const page = await (await browser.newContext({ serviceWorkers: 'block' })).newPage();
      await draw(page, base, look, width);
      const d = await drawn(page);
      await page.context().close();
      return d;
    };
    const [now, was, phone] = [await at('shaped', 1400), await at('plain', 1400), await at('shaped', 390)];
    expect(now.buttons, 'THE MAIN BUTTON FOLLOWS THE THEME').toContain(rgb(value('shaped')['button.primary.background']));
    expect(was.buttons, 'no value').toContain(rgb(value('plain')['color.brand.primary']));
    expect(now.sheets, 'THE SHEET FOLLOWS THE THEME').toContain('20px');
    expect(was.sheets, 'no value: one flat page').not.toContain('20px');
    expect(phone.sheets, 'TO THE EDGES ON A PHONE').not.toContain('20px');
  });
