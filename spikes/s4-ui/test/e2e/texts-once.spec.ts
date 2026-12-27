// G-PCW-58 (k-app-texts-once): a built document leaves its locale's fixed runtime texts to one file,
// texts/<tenant>/<locale>-<content hash>.json, which the app reads once per locale and joins under the document's own
// strings. Web and
// native, on the built fixture files (no mocked documents), in French so an English fallback cannot pass for the text.
import { test, expect } from '@playwright/test';
import { horizontalOverflow, NATIVE, noErrors, open, url, WEB } from './util.ts';

const PLANNER = { tenant: 'brightpath', roles: 'planner', route: 'page.learners' };

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const)
  for (const width of [375, 768, 1440])
    test(`TEXTS ONCE ${kind} ${width}: THE FIXED TEXTS COME FROM ONE FILE PER LOCALE`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const texts: string[] = [];
      const docs: any[] = [];
      page.on('request', (r) => r.url().includes('/texts/') && texts.push(new URL(r.url()).pathname));
      page.on('response', async (r) => {
        if (r.url().includes('/docs/') && r.ok()) docs.push(await r.json().catch(() => null));
      });
      noErrors(await open(page, url(base, PLANNER, client, 'fr'), kind === 'native'));
      // the main navigation's name is a runtime text: it is French only if the file was read and joined
      await expect(page.getByRole('navigation', { name: 'Principal' }).first(), `TEXTS ONCE ${kind}: A RUNTIME TEXT FROM THE LOCALE FILE`).toBeVisible();
      const doc = docs.find((d) => d?.kind === 'screen');
      expect(doc?.texts, 'the document names its texts file, by locale and content').toMatch(/^fr-[0-9a-f]{8}$/);
      expect(Object.keys(doc.strings).filter((k) => k.startsWith('runtime.')), 'the document carries no runtime family').toEqual([]);
      // another page of the same locale, opened inside the app, reads no second copy
      const before = docs.length;
      await page.evaluate(() => (location.hash = '#/page.home'));
      await expect.poll(() => docs.length, { message: 'the next page is read' }).toBeGreaterThan(before);
      await expect(page.getByRole('navigation', { name: 'Principal' }).first()).toBeVisible();
      expect(texts.filter((p) => p.endsWith(`/texts/brightpath/${doc.texts}.json`)).length, `TEXTS ONCE ${kind}: READ ONCE PER LOCALE`).toBe(1);
      const o = await horizontalOverflow(page);
      expect(o.scroll, `no page overflow at ${width}`).toBeLessThanOrEqual(o.client);
    });

// pre-review #3: a language change in the phone app keeps the page on screen while the new language's texts load, as
// it did while the next document loaded (never the loading state in between)
test('TEXTS ONCE native: A LANGUAGE CHANGE KEEPS THE PAGE WHILE ITS TEXTS LOAD', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const COORD = { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' };
  await page.route(`**/data/${COORD.tenant}.json`, async (route) => {
    const res = await route.fetch();
    await route.fulfill({ response: res, json: { ...(await res.json()), languages: { offered: ['en', 'fr'], default: 'en' } } });
  });
  let release!: () => void;
  const held = new Promise<void>((r) => (release = r));
  let asked = false;
  await page.route(`**/texts/${COORD.tenant}/fr-*.json`, async (route) => {
    asked = true;
    await held;
    await route.fallback();
  });
  noErrors(await open(page, url(NATIVE, COORD, 'native-1.4'), true));
  const group = page.getByRole('radiogroup', { name: 'Language' });
  await group.getByRole('radio', { name: 'Français' }).click();
  await expect.poll(() => asked, { message: 'the French texts are asked' }).toBe(true);
  await page.waitForTimeout(300);
  await expect(group, 'TEXTS ONCE native: A LANGUAGE CHANGE KEEPS THE PAGE WHILE ITS TEXTS LOAD').toBeVisible();
  release();
  await expect(page.getByRole('radiogroup', { name: 'Langue' }), 'the page shows French once its texts are in').toBeVisible();
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
