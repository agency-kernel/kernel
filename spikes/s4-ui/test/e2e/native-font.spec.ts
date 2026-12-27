// ds-phone-feel: the phone app is drawn in the look's font, as the web app is. Every text and input of the example pages
// asks for it, and in a browser the font arrives by the brand's own linked sheet (a device: test/unit/native-font.test.ts).
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { compileTheme } from '@s4/compiler';
import { core } from '../unit/helpers';
import { NATIVE, open, SCREENS, url } from './util';

const FONT = readFileSync(new URL('../../fixtures/core/fonts/schibsted-grotesk-latin-wght-normal.woff2', import.meta.url));
const face = (tenant: string) => `@font-face { font-family: "Schibsted Grotesk"; src: url("../../brand/${tenant}/f.woff2") format("woff2"); font-weight: 400 900 }`;

test('native: every text of the example pages asks for the look\'s font, and the font arrives', async ({ browser }) => {
  for (const s of SCREENS)
    for (const width of [375, 1440]) {
      const page = await (await browser.newContext({ serviceWorkers: 'block' })).newPage();
      await page.setViewportSize({ width, height: 900 });
      await page.route('**/theme/*/*-*.json', (r) => {
        const m = /(light|dark|high-contrast)-([a-z]+)(?:-([a-z]+))?\.json/.exec(r.request().url());
        return m ? r.fulfill({ json: compileTheme(core.tokens, core.resolver, { look: 'modern', brand: { color: '#0f766e' } }, m[1], m[2], undefined, m[3]) }) : r.fallback();
      });
      await page.route('**/theme/*/brand.json', (r) => r.fulfill({ json: { light: { logo: {}, fonts: [], fontsCss: `theme/${s.tenant}/brand-fonts.css` } } }));
      await page.route('**/theme/*/brand-fonts.css', (r) => r.fulfill({ contentType: 'text/css', body: face(s.tenant) }));
      await page.route('**/brand/*/f.woff2', (r) => r.fulfill({ contentType: 'font/woff2', body: FONT }));
      await open(page, url(NATIVE, s, 'web-1'), true);
      const texts = await page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('#root *')]
          .filter((e) => e.checkVisibility() && (e.matches('input, textarea') || [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent!.trim())))
          .map((e) => [/^"?Schibsted Grotesk/.test(getComputedStyle(e).fontFamily), `${e.tagName} ${(e.textContent || e.getAttribute('aria-label') || '').slice(0, 40)}`] as const),
      );
      expect(texts.length, `${s.name} at ${width} has text`).toBeGreaterThan(5);
      expect(texts.filter(([ok]) => !ok).map(([, t]) => t), `ANOTHER FONT on ${s.name} at ${width}`).toEqual([]);
      await expect.poll(() => page.evaluate(() => [...document.fonts].map((f) => f.status)), 'THE FONT ARRIVES').toEqual(['loaded']);
      await page.context().close();
    }
});
