// k-client-diagnostics part 2, web and the phone app: what nobody caught is reported to our own server
// (`POST /v1/diagnostics`), each distinct crash once, naming the app and the page shown, and nothing that names the
// person or what they see. The server here is the test's own (page.route). The call's report is in video-call.spec.
import { expect, test, type Page } from '@playwright/test';
import { NATIVE, url, WEB } from './util.ts';

const AT = { tenant: 'oakridge-tutoring', roles: 'tutor', route: 'page.sessions' };
const KEYS = ['app_version', 'client', 'kind', 'message', 'platform', 'route', 'stack'];

/** `rows`: one row for every list (a table then draws its columns). */
async function server(page: Page, rows: Record<string, unknown>[] = []) {
  const reports: Record<string, unknown>[] = [];
  await page.route('**/v1/**', (route) => {
    const r = route.request();
    if (new URL(r.url()).pathname === '/v1/diagnostics' && r.method() === 'POST')
      return (reports.push(r.postDataJSON()), route.fulfill({ json: { kept: true } }));
    // an entity's meta with no fields (the page's filters read them)
    if (new URL(r.url()).pathname.startsWith('/v1/meta/')) return route.fulfill({ json: { fields: [] } });
    return route.fulfill({ json: { items: rows, rows, more: false } });
  });
  return reports;
}

for (const [kind, base, client, ready, app] of [
  ['web', WEB, 'web-1', '.app[data-state="ready"]', { client: 'web', platform: 'web' }],
  ['native', NATIVE, 'native-1.4', '[data-testid="state-ready"]', { client: 'native', platform: 'web' }],
] as const)
  test(`${kind}: a crash nobody caught is reported once, naming the page and not the person`, async ({ page }) => {
    const reports = await server(page);
    await page.goto(url(base, AT, client));
    await page.locator(ready).waitFor({ timeout: 15_000 });
    // the same crash twice, and a promise that failed with nobody waiting on it
    await page.evaluate(() => {
      for (let i = 0; i < 2; i++)
        setTimeout(() => {
          throw new Error('forced crash');
        });
      void Promise.reject(new Error('forced rejection'));
    });
    await expect.poll(() => reports.map((r) => r.message).sort(), `${kind}: EACH CRASH IS REPORTED ONCE`).toEqual(['forced crash', 'forced rejection']);
    await page.waitForTimeout(300);
    expect(reports, `${kind}: EACH CRASH IS REPORTED ONCE`).toHaveLength(2);
    for (const r of reports) {
      expect(Object.keys(r).sort(), `${kind}: A REPORT HOLDS ONLY ITS FIELDS`).toEqual(KEYS);
      expect(r, `${kind}: THE APP AND THE PAGE ARE NAMED`).toMatchObject({ ...app, kind: 'crash', route: 'page.sessions' });
      expect(String(r.stack), `${kind}: THE STACK GOES WITH IT`).toContain('forced');
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

// rev6 kmob #265: a block that crashes while it draws is caught by its safety net (registry `Safe`), so nothing
// reaches the window; the safety net reports it.
const blocksOf = (n: any): any[] => (n && typeof n === 'object' ? [n, ...(n.children ?? []).flatMap(blocksOf)] : []);
for (const [kind, base, client, ready] of [
  ['web', WEB, 'web-1', '.app[data-state="ready"]'],
  ['native', NATIVE, 'native-1.4', '[data-testid="state-ready"]'],
] as const)
  test(`${kind}: a block that crashes while it draws is reported once, and the safety net shows`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const reports = await server(page, [{ id: 's1' }]);
    let broken = '';
    await page.route('**/docs/**', async (route) => {
      const res = await route.fetch();
      const doc = await res.json();
      const b = doc.kind === 'screen' ? blocksOf(doc.root).find((x) => Array.isArray(x.props?.columns)) : undefined;
      if (b) {
        b.props.columns = { not: 'a list' };
        broken = b.id;
      }
      await route.fulfill({ response: res, json: doc });
    });
    await page.goto(url(base, AT, client));
    await page.locator(ready).waitFor({ timeout: 15_000 });
    expect(broken, 'the page has a table to break').not.toEqual('');
    await expect(page.getByText('cannot be shown in this version').first()).toBeVisible();
    await expect.poll(() => reports.length, `${kind}: A BLOCK'S CRASH IS REPORTED`).toBeGreaterThan(0);
    await page.waitForTimeout(300);
    expect(reports, `${kind}: A BLOCK'S CRASH IS REPORTED`).toHaveLength(1);
    expect(reports[0], `${kind}: A CRASH ON THE FIRST PAGE NAMES IT`).toMatchObject({
      ...(kind === 'web' ? { client: 'web' } : { client: 'native' }),
      kind: 'crash',
      route: 'page.sessions',
    });
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });

// rev6 kmob #448 FYI: a crash while the app reads its clients file, before the app is drawn, is kept and sent once the
// app has its API, on the phone app as on the web (each starts reporting before it reads anything).
for (const [kind, base, client, ready] of [
  ['web', WEB, 'web-1', '.app[data-state="ready"]'],
  ['native', NATIVE, 'native-1.4', '[data-testid="state-ready"]'],
] as const)
  test(`${kind}: a crash while the app reads its clients file is reported once the app has its API`, async ({ page }) => {
    const reports = await server(page);
    let release: () => void = () => undefined;
    const held = new Promise<void>((done) => (release = done));
    let asked: () => void = () => undefined;
    const reading = new Promise<void>((done) => (asked = done));
    await page.route('**/clients.json', async (route) => {
      asked();
      await held;
      await route.continue();
    });
    void page.goto(url(base, AT, client));
    await reading;
    // nothing of the app is drawn yet: what breaks now has nobody to send it to
    await page.evaluate(() =>
      setTimeout(() => {
        throw new Error('forced start-up crash');
      }),
    );
    await page.waitForTimeout(100);
    release();
    await page.locator(ready).waitFor({ timeout: 15_000 });
    await expect.poll(() => reports.map((r) => r.message), `${kind}: A CRASH WHILE THE APP STARTS IS LOST`).toContain('forced start-up crash');
    await page.waitForTimeout(300);
    expect(
      reports.filter((r) => r.message === 'forced start-up crash'),
      `${kind}: A CRASH WHILE THE APP STARTS IS LOST`,
    ).toHaveLength(1);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
  });
