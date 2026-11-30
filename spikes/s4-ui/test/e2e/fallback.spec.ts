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

// The fallback rule (UI conception, principle 6): a document from a newer server may name a format, tone, icon or
// prop value this build does not know. Each renders as plain text or nothing; the screen never errors.
const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
type Tamper = (doc: any) => void;
async function tampered(page: any, tamper: Tamper) {
  await page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    if (doc.kind === 'screen') tamper(doc);
    await route.fulfill({ response: res, json: doc });
  });
}
const allBlocks = (doc: any) => blocks(doc.root);

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`(e) ${kind}: unknown formats, tones and icons render as plain text or nothing`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await tampered(page, (doc) => {
      for (const it of [...doc.nav.items, ...doc.nav.more]) it.icon = 'no-such-icon';
      for (const b of allBlocks(doc)) {
        if (Array.isArray(b.props.columns))
          b.props.columns = b.props.columns.map((c: any) => ({ ...(typeof c === 'string' ? { field: c } : c), format: 'gizmo-format', tones: JSON.parse('{"paid":"no-such-tone","__proto__":"danger"}') }));
        if (b.block === 'tile@1') b.props.format = 'gizmo-format';
        if (b.props.card) b.props.card.tones = { paid: 'no-such-tone' };
      }
    });
    noErrors(await open(page, url(base, FIN, kind === 'web' ? 'web-1' : 'native-1.0'), kind === 'native'));
    await expect(page.getByRole('main')).not.toBeEmpty();
    await expect(page.getByText('cannot be shown in this version')).toHaveCount(0);
    // the raw values are shown as text: an invoice number reads as itself
    await expect(page.getByRole('main').getByText(/\S/).first()).toBeVisible();
    if (kind === 'web') await expect(page.locator('svg[data-icon]')).toHaveCount(0);
  });

  test(`(e) ${kind}: a block sent a prop value of a shape it cannot read shows the safety net, the rest renders`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    let broken = '';
    await tampered(page, (doc) => {
      const b = allBlocks(doc).find((x: any) => Array.isArray(x.props.columns));
      if (b) {
        b.props.columns = { not: 'a list' };
        if (b.props.card) b.props.card = 'not a card';
        broken = b.id;
      }
    });
    const errors: string[] = [];
    page.on('pageerror', (e: Error) => errors.push(e.message));
    await page.goto(url(base, FIN, kind === 'web' ? 'web-1' : 'native-1.0'));
    await page.locator(kind === 'native' ? '[data-testid="state-ready"]' : '.app[data-state="ready"]').waitFor({ timeout: 15_000 });
    await page.waitForLoadState('networkidle');
    expect(broken, 'the page has a table to break').not.toEqual('');
    // React reports the caught error on the console; nothing reaches the page as an uncaught error
    expect(errors).toEqual([]);
    await expect(page.getByText('cannot be shown in this version').first()).toBeVisible();
    await expect(page.getByRole('navigation').first()).toBeVisible();
  });
}

// The safety net is per record, not for the life of the screen: a block that could not draw one visit draws the next.
for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`(e) ${kind}: a block that failed on one record draws again on the next`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    // visit v1's start is a number the calendar cannot read; v2's is a normal instant
    await page.route('**/data/northwind-care.json', async (route: any) => {
      const res = await route.fetch();
      const data = await res.json();
      for (const r of data.rows['q.occurrence.one'] ?? []) if (r.id === 'v1') r.start = 0;
      await route.fulfill({ response: res, json: data });
    });
    await tampered(page, (doc) => {
      if (doc.page !== 'page.visit') return;
      doc.root.children.push({ type: 'block', id: 'probe_cal', block: 'calendar@1', props: { source: 'visit', title: 'Probe', views: ['agenda'], event: { title: 'title', start: 'start', end: 'end' } }, actions: [] });
    });
    const errors: string[] = [];
    page.on('pageerror', (e: Error) => errors.push(e.message));
    const ready = kind === 'native' ? '[data-testid="state-ready"]' : '.app[data-state="ready"]';
    await page.goto(url(base, { tenant: 'northwind-care', roles: 'carer', route: 'page.visit', args: 'id=v1' }, client));
    await page.locator(ready).waitFor({ timeout: 15_000 });
    await expect(page.getByText('cannot be shown in this version')).toHaveCount(1);
    await page.evaluate(() => (location.hash = '#/page.visit?id=v2'));
    await expect(page.getByText('cannot be shown in this version')).toHaveCount(0);
    await expect(page.getByText('Probe').first()).toBeVisible();
    expect(errors).toEqual([]);
  });
}
