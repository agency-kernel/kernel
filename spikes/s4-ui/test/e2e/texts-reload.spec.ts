// k-texts-reload (G-PCW-58, k-app-texts-once's DONE text): a runtime text comes from its locale's texts file in both
// languages, on first open and after a reload, online on web and native and offline on the web (the service worker
// keeps texts/ with the documents). The main navigation's name is a runtime text ("Main", "Principal").
import { test, expect, type Page } from '@playwright/test';
import { horizontalOverflow, NATIVE, noErrors, open, url, WEB } from './util.ts';

const PLANNER = { tenant: 'brightpath', roles: 'planner', route: 'page.learners' };
const NAV = { en: 'Main', fr: 'Principal' } as const;
/** The English name is also the renderers' own fallback, so online the English file is served with a marked name: it
 *  shows only if the file was read and joined. */
const MARKED = 'Main (from the texts file)';
const nav = (page: Page, name: string) => page.getByRole('navigation', { name, exact: true }).first();
/** The texts files read, by path. */
const watch = (page: Page) => {
  const read: string[] = [];
  page.on('request', (r) => r.url().includes('/texts/') && read.push(new URL(r.url()).pathname));
  return read;
};
const own = (errors: string[]) => errors.filter((e) => !/Failed to load resource/.test(e));

const cases = [['web', WEB, 'web-1', 375], ['web', WEB, 'web-1', 768], ['web', WEB, 'web-1', 1440], ['native', NATIVE, 'native-1.4', 375]] as const;
for (const [kind, base, client, width] of cases)
  for (const locale of ['en', 'fr'] as const)
    test(`TEXTS RELOAD ${kind} ${width} ${locale}: the runtime texts show on first open and after a reload`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const read = watch(page);
      if (locale === 'en')
        await page.route('**/texts/brightpath/en-*.json', async (route) => {
          const res = await route.fetch();
          const body = await res.json();
          await route.fulfill({ response: res, json: { ...body, 'runtime.main_nav': MARKED } });
        });
      const name = locale === 'en' ? MARKED : NAV.fr;
      const errors = await open(page, url(base, PLANNER, client, locale), kind === 'native');
      await expect(nav(page, name), `TEXTS RELOAD ${kind} ${locale}: ON FIRST OPEN`).toBeVisible();
      const mine = () => read.filter((p) => p.includes(`/texts/brightpath/${locale}-`)).length;
      expect(mine(), 'its locale file is read once').toBe(1);
      await page.reload();
      await expect(nav(page, name), `TEXTS RELOAD ${kind} ${locale}: AFTER A RELOAD`).toBeVisible();
      expect(mine(), 'the reload reads it again').toBe(2);
      expect(read.length, 'no other locale file is read').toBe(mine());
      const o = await horizontalOverflow(page);
      expect(o.scroll, `no page overflow at ${width}`).toBeLessThanOrEqual(o.client);
      noErrors(own(errors));
    });

// Offline the service worker answers from what it keeps (a route does not reach its own fetch). Before going offline
// the kept texts file of the locale is given a marked name: offline, only that file, joined, can show it.
test.describe('offline', () => {
  test.use({ serviceWorkers: 'allow' });
  for (const locale of ['en', 'fr'] as const)
    test(`TEXTS RELOAD web 375 ${locale}: offline, a reload shows the runtime texts from the kept file`, async ({ page, context }) => {
      await page.setViewportSize({ width: 375, height: 900 });
      const errors = await open(page, url(WEB, PLANNER, 'web-1', locale), false);
      await expect(nav(page, NAV[locale])).toBeVisible();
      await page.evaluate(() => navigator.serviceWorker.ready);
      // a reload under the worker, so it keeps what the page reads (documents and texts)
      await page.reload();
      await expect(nav(page, NAV[locale])).toBeVisible();
      expect(await page.evaluate(() => !!navigator.serviceWorker.controller)).toBe(true);
      const marked = `${NAV[locale]} (kept)`;
      const found = await page.evaluate(
        async ([loc, name]) => {
          for (const key of await caches.keys()) {
            const cache = await caches.open(key);
            for (const req of await cache.keys())
              if (new URL(req.url).pathname.includes(`/texts/brightpath/${loc}-`)) {
                const body = await (await cache.match(req))!.json();
                await cache.put(req, new Response(JSON.stringify({ ...body, 'runtime.main_nav': name }), { headers: { 'content-type': 'application/json' } }));
                return true;
              }
          }
          return false;
        },
        [locale, marked] as const,
      );
      expect(found, 'TEXTS RELOAD offline: THE WORKER KEEPS THE TEXTS FILE').toBe(true);
      await context.setOffline(true);
      await page.reload();
      await expect(nav(page, marked), `TEXTS RELOAD offline ${locale}: THE KEPT TEXTS SHOW`).toBeVisible();
      noErrors(own(errors));
    });
});
