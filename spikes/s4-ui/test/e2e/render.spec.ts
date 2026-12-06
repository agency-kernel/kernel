// (a) both agencies render at the 5 size classes on the web renderer and on the Expo renderer (via
// react-native-web), with screenshots. (c) 320 px reflow without horizontal scroll, every page and role set.
import { test, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { a11yTree, horizontalOverflow, NATIVE, noErrors, open, SCREENS, SIZE_OF, url, WEB, WIDTHS } from './util.ts';

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  for (const s of SCREENS) {
    for (const w of WIDTHS) {
      test(`(a) ${kind} ${s.name} @${w}`, async ({ page }) => {
        await page.setViewportSize({ width: w, height: 900 });
        const errors = await open(page, url(base, s, client), kind === 'native');
        noErrors(errors);
        if (kind === 'web') await expect(page.locator('.app')).toHaveAttribute('data-size', SIZE_OF[w]);
        await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
        await expect(page.getByRole('main')).not.toBeEmpty();
        const tree = await a11yTree(page);
        expect(tree.filter((l) => /^(table|list|region|form|status|tablist)/.test(l)).length, 'renders blocks').toBeGreaterThan(0);
        const o = await horizontalOverflow(page);
        expect(o.scroll, 'no horizontal scroll').toBeLessThanOrEqual(o.client);
        await page.screenshot({ path: `out/shots/${kind}/${s.name}-${w}.png` });
      });
    }
  }
}

// every route of every role set, at 320 px, on both renderers
const ROUTES: Record<string, { roleSets: string[]; routes: string[] }> = {
  'northwind-care': { roleSets: ['carer', 'coordinator', 'carer+coordinator'], routes: ['page.home', 'page.round', 'page.visit?id=v2', 'page.planning', 'page.team', 'page.me'] },
  brightpath: { roleSets: ['planner', 'tutor', 'finance', 'finance+planner'], routes: ['page.home', 'page.planning', 'page.learners', 'page.my_week', 'page.cohorts', 'page.invoices', 'page.analytics'] },
};
for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  for (const [tenant, cfg] of Object.entries(ROUTES)) {
    test(`(c) ${kind} ${tenant} reflow at 320 px`, async ({ page }) => {
      await page.setViewportSize({ width: 320, height: 800 });
      const fails: string[] = [];
      for (const roles of cfg.roleSets)
        for (const r of cfg.routes) {
          const [route, args] = r.split('?');
          const errors = await open(page, url(base, { tenant, roles, route, args }, client), kind === 'native');
          noErrors(errors);
          // open every collapsed region and the first tab of every tab list too; the buttons are taken once, since
          // opening one disclosure (an inbox message) can close another and shift positions
          for (const b of await page.getByRole('button', { expanded: false }).elementHandles()) await b.click({ timeout: 2000 }).catch(() => {});
          const o = await horizontalOverflow(page);
          if (o.scroll > 320) fails.push(`${roles} ${r}: scrollWidth ${o.scroll}`);
        }
      expect(fails).toEqual([]);
    });
  }
}
