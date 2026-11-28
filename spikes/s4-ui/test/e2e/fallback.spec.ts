// (e) an old client capability set gets fallbacks, not crashes; a block the build never heard of renders
// the renderer's own safety net; a client below the minimum version gets the update screen.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const ROUTES = [
  { tenant: 'northwind-care', roles: 'carer', route: 'page.home' },
  { tenant: 'northwind-care', roles: 'carer', route: 'page.visit', args: 'id=v2' },
  { tenant: 'northwind-care', roles: 'coordinator', route: 'page.planning' },
  { tenant: 'brightpath', roles: 'planner', route: 'page.planning' },
  { tenant: 'brightpath', roles: 'tutor', route: 'page.my_week' },
  { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' },
];

const REF = /^(command|query|source|route|plugin)$/;
function refsOf(v: any, out: string[] = []): string[] {
  if (Array.isArray(v)) v.forEach((x) => refsOf(x, out));
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) typeof x === 'string' && REF.test(k) ? out.push(`${k}:${x}`) : refsOf(x, out);
  return out;
}
function blocks(n: any, out: any[] = []): any[] {
  if (!n || typeof n !== 'object') return out;
  if (n.type === 'block') out.push(n);
  for (const k of ['children', 'primary', 'secondary']) (n[k] ?? []).forEach((c: any) => blocks(c, out));
  (n.tabs ?? []).forEach((t: any) => t.children.forEach((c: any) => blocks(c, out)));
  if (n.template) blocks(n.template, out);
  return out;
}

for (const r of ROUTES) {
  for (const w of [360, 1400]) {
    test(`(e) native-1.0 ${r.tenant} ${r.roles} ${r.route} @${w}`, async ({ page }) => {
      await page.setViewportSize({ width: w, height: 900 });
      noErrors(await open(page, url(NATIVE, r, 'native-1.0'), true));
      await expect(page.getByRole('main')).not.toBeEmpty();
      const doc = await page.evaluate(() => (globalThis as any).__s4);
      const known: Record<string, string[]> = await (await page.request.get(`${NATIVE}/blocks.json`)).json();
      const caps: string[] = (await (await page.request.get(`${NATIVE}/clients.json`)).json()).find((c: any) => c.id === 'native-1.0').blocks;
      // the fallback document carries none of the newer block's bindings
      const replaced = new Set(doc.fallbacks.filter((f: any) => !f.node.includes('.')).map((f: any) => f.node));
      for (const b of blocks(doc.root)) {
        expect(caps, `${b.id}: ${b.block} sent to native-1.0`).toContain(b.block);
        for (const k of Object.keys(b.props)) expect(known[b.block].concat(['fields_meta']), `${b.id} (${b.block}) carries ${k}`).toContain(k);
        if (b.block === 'notice@1' && replaced.has(b.id)) {
          expect(refsOf(b.props), `${b.id}: update notice with bindings`).toEqual([]);
          expect(b.actions, `${b.id}: update notice with actions`).toEqual([]);
        }
      }
      expect(replaced.size).toBeGreaterThan(0);
      // every update notice is shown (some sit in a tab that is not selected: visit every tab)
      const notices = doc.fallbacks.filter((f: any) => f.to === 'notice@1').length;
      let seen = await page.getByRole('status').count();
      for (const tab of await page.getByRole('tab').all()) {
        await tab.click();
        seen += await page.getByRole('status').count();
      }
      expect(seen).toBeGreaterThanOrEqual(notices);
      if (r.route === 'page.my_week') await expect(page.getByRole('table').first()).toBeVisible();
      if (w === 360 && r.route === 'page.planning' && r.tenant === 'brightpath') await page.screenshot({ path: 'out/shots/native/old-client-bp-planning-360.png' });
    });
  }
}

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`(e) ${kind}: unknown block from a newer server renders the safety net`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 900 });
    for (const r of ROUTES) {
      noErrors(await open(page, url(base, r, 'web-1-unknown-block'), kind === 'native'));
      const tree = await page.getByRole('status').allTextContents();
      expect(tree.join(' ')).toContain('cannot be shown in this version');
    }
  });
  test(`(e) ${kind}: client below minimum version gets the update screen`, async ({ page }) => {
    noErrors(await open(page, url(base, ROUTES[0], 'native-0.9', 'fr'), kind === 'native'));
    await expect(page.getByRole('alert')).toContainText('0.9.2');
  });
}
