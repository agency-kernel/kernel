// k-deploy-refresh part 2 in the browser, with two versions of the web app: an open page moves to the version deployed
// at its next page change, the browser's Back included; an app older than the platform allows (`GET /v1/me/client`)
// tells the person at once and asks to update only once the form in progress is saved, which keeps what they typed.
// The server is the test's own (page.route); the version deployed is what `clients.json` says.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const page_ = (id: string) => ({
  format: 'ui/1',
  id: `page.${id}`,
  route: `/${id}`,
  title: { t: 'title.learners' },
  layout: {
    type: 'stack',
    id: 'root',
    children: [
      {
        type: 'block',
        id: 'person',
        block: 'form@2',
        props: {
          entity: 'individual',
          mode: 'create',
          title: { t: 'title.learners' },
          command: 'learner.create',
          layout: [{ fields: ['first_name', 'last_name'] }],
        },
      },
    ],
  },
});
const CURRENT = core.clients.find((c) => c.id === 'web-1')!.app_version;

/** The server: `deployed()` is the web app's version in `clients.json`, `oldest()` the platform's oldest versions. */
async function open(page: Page, deployed: () => string, oldest: () => Record<string, string>, native = false) {
  const [base, id, ready] = native ? [NATIVE, 'native-1.4', '[data-testid="state-ready"]'] : [WEB, 'web-1', '.app[data-state="ready"]'];
  const files: any = structuredClone(loadTenant(TENANT));
  for (const id of ['one', 'two', 'three']) files.pages[`page.${id}`] = page_(id);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === id)!;
  await page.route(`**/docs/${TENANT}/${id}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) =>
    json(route, 200, {
      tenant: TENANT,
      commands: files.tenant.commands,
      cedar: files.cedar,
      rows: files.data,
      api: files.tenant.api ?? 'mock',
      queries: files.tenant.queries,
    }),
  );
  const asked = { clients: 0 };
  const all = await (await page.request.get(`${base}/clients.json`)).json();
  await page.route('**/clients.json', (route) => {
    asked.clients++;
    return json(
      route,
      200,
      all.map((c: any) => (c.id === 'web-1' ? { ...c, app_version: deployed() } : c)),
    );
  });
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, a] = u.pathname.split('/').filter(Boolean);
    if (kind === 'me' && a === 'client') return json(route, 200, { min_version: { web: '0.0.0', ios: '0.0.0', android: '0.0.0', ...oldest() } });
    if (kind === 'popups') return json(route, 200, { popup: null, banners: [] });
    if (kind === 'meta') return blueprints[a] ? json(route, 200, meta(a)) : json(route, 404, {});
    if (u.searchParams.get('dry_run') === 'true') return json(route, 200, { record: { id: 'new', ...route.request().postDataJSON() } });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.clock.install();
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=${id}&locale=en#/page.one`);
  await page.locator(ready).waitFor({ timeout: 15_000 });
  // what a load from the server forgets
  await page.evaluate(() => ((window as any).__drawnHere = true));
  return asked;
}

const drawnHere = (page: Page) => page.evaluate(() => (window as any).__drawnHere === true);
const go = (page: Page, hash: string) => page.evaluate((h) => (location.hash = h), hash);
/** A page change that loads the page from the server. */
async function loaded(page: Page, change: () => Promise<unknown>, message: string) {
  const load = page.waitForEvent('load', { timeout: 5000 }).then(
    () => true,
    () => false,
  );
  await change();
  expect(await load, message).toBe(true);
  await page.locator('.app[data-state="ready"]').waitFor();
  expect(await drawnHere(page)).toBe(false);
}

test('two versions: the page goes on drawing itself until another is deployed, then its next page change loads it', async ({ page }) => {
  let deployed = CURRENT;
  const asked = await open(
    page,
    () => deployed,
    () => ({}),
  );
  await expect
    .poll(() => page.evaluate(() => (window as any).__s4deploy !== undefined || document.querySelector('.app[data-state="ready"]') !== null))
    .toBe(true);
  await page.waitForTimeout(300);
  const opened = asked.clients;
  await go(page, '#/page.two');
  await expect(page).toHaveURL(/#\/page\.two$/);
  await go(page, '#/page.three');
  await go(page, '#/page.two');
  await page.waitForTimeout(300);
  expect(await drawnHere(page), 'DEPLOY UI: THE SAME VERSION LOADS EACH PAGE').toBe(true);
  expect(asked.clients, 'DEPLOY UI: EACH PAGE CHANGE ASKS THE SERVER').toBe(opened);
  // the new version is deployed; the next check (at most every 30 s) learns it at a page change, the one after loads it
  deployed = '9.9.9';
  await page.clock.fastForward(31_000);
  const before = asked.clients;
  await go(page, '#/page.one');
  await expect.poll(() => asked.clients, 'the page change asks which version is deployed').toBeGreaterThan(before);
  await expect.poll(() => page.evaluate(() => (window as any).__s4deploy?.newer === true), 'DEPLOY UI: A NEW VERSION IS NEVER LEARNT').toBe(true);
  expect(await drawnHere(page)).toBe(true);
  await loaded(page, () => go(page, '#/page.three'), 'DEPLOY UI: A PAGE CHANGE KEEPS THE OLD VERSION');
  await expect(page).toHaveURL(/#\/page\.three$/);
  // the page loaded is the version deployed: it goes on drawing itself
  await page.evaluate(() => ((window as any).__drawnHere = true));
  await page.clock.fastForward(31_000);
  await go(page, '#/page.one');
  await page.waitForTimeout(300);
  await go(page, '#/page.two');
  await expect(page).toHaveURL(/#\/page\.two$/);
  expect(await drawnHere(page), 'DEPLOY UI: THE VERSION DEPLOYED LOADS ITSELF AGAIN').toBe(true);
});

test("two versions: the browser's Back loads the version deployed too", async ({ page }) => {
  let deployed = CURRENT;
  await open(
    page,
    () => deployed,
    () => ({}),
  );
  await go(page, '#/page.two');
  deployed = '9.9.9';
  await page.clock.fastForward(31_000);
  await go(page, '#/page.three');
  await expect.poll(() => page.evaluate(() => (window as any).__s4deploy?.newer === true)).toBe(true);
  expect(await drawnHere(page)).toBe(true);
  await loaded(page, () => page.goBack(), 'DEPLOY UI: BACK KEEPS THE OLD VERSION');
  await expect(page).toHaveURL(/#\/page\.two$/);
});

test('two versions: new args on the page shown keep it, and what was typed in it', async ({ page }) => {
  let deployed = CURRENT;
  await open(
    page,
    () => deployed,
    () => ({}),
  );
  deployed = '9.9.9';
  await page.clock.fastForward(31_000);
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect.poll(() => page.evaluate(() => (window as any).__s4deploy?.newer === true)).toBe(true);
  const name = page.getByRole('textbox', { name: /^first name/i });
  await name.fill('Ada');
  // a tab preset, a timeframe or a drawer: the same page, new args
  await go(page, '#/page.one?status=open');
  await expect(page).toHaveURL(/#\/page\.one\?status=open$/);
  await page.waitForTimeout(300);
  expect(await drawnHere(page), 'DEPLOY UI: NEW ARGS ON THE SAME PAGE LOAD IT FROM THE SERVER').toBe(true);
  await expect(name).toHaveValue('Ada');
  await loaded(page, () => go(page, '#/page.two'), 'DEPLOY UI: A PAGE CHANGE KEEPS THE OLD VERSION');
});

for (const native of [false, true])
  test(`${native ? 'native' : 'web'}: too old: told at once, asked to update once the form is saved, and what was typed is kept until then`, async ({
    page,
  }) => {
    const [soon, update] = native ? ['[data-testid="deploy-too-old"]', '[data-testid="deploy-update"]'] : ['[data-deploy="too-old"]', '[data-deploy="update"]'];
    await open(
      page,
      () => CURRENT,
      () => ({}),
      native,
    );
    const first = page.getByRole('textbox', { name: /^first name/i });
    await first.fill('Ada');
    // the platform now refuses this version: the next check (a page change after 30 s) learns it
    await page.unroute('**/v1/**');
    await page.route('**/v1/**', async (route) => {
      const u = new URL(route.request().url());
      const [, kind, a] = u.pathname.split('/').filter(Boolean);
      if (kind === 'me' && a === 'client')
        return json(route, 200, {
          min_version: native ? { web: '0.0.0', ios: '99.0.0', android: '0.0.0' } : { web: '99.0.0', ios: '0.0.0', android: '0.0.0' },
        });
      if (kind === 'meta') return blueprints[a] ? json(route, 200, meta(a)) : json(route, 404, {});
      if (u.searchParams.get('dry_run') === 'true') return json(route, 200, { record: { id: 'new', ...route.request().postDataJSON() } });
      return json(route, 200, { items: [], total: 0, can: { create: true } });
    });
    await page.clock.fastForward(31_000);
    await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
    await expect
      .poll(() => page.evaluate(() => (window as any).__s4deploy?.tooOld), "DEPLOY UI: THE APP READS ANOTHER PLATFORM'S OLDEST VERSION")
      .toBe('99.0.0');
    await expect(page.locator(soon), `DEPLOY UI: A TOO OLD ${native ? 'PHONE' : 'WEB'} APP IS NOT TOLD`).toBeVisible();
    await page.waitForTimeout(300);
    await expect(page.locator(update), 'DEPLOY UI: THE UPDATE IS ASKED OVER A FORM IN PROGRESS').toHaveCount(0);
    await expect(first, 'DEPLOY UI: WHAT WAS TYPED IS LOST').toHaveValue('Ada');
    await page
      .getByRole('button', { name: /save|create|add/i })
      .last()
      .click();
    await expect(page.locator(update), `DEPLOY UI: THE ${native ? 'PHONE' : 'WEB'} APP NEVER ASKS TO UPDATE`).toBeVisible();
    if (!native) await expect(page.getByRole('button', { name: 'Update' }), 'DEPLOY UI: NO WAY TO UPDATE').toBeVisible();
  });

test('web: too old: the update waits until another dialog open on the page is closed', async ({ page }) => {
  let oldest: Record<string, string> = {};
  await open(
    page,
    () => CURRENT,
    () => oldest,
  );
  // a dialog of the page (an import preview, a confirmation) that holds no form
  await page.evaluate(() => {
    const d = document.createElement('div');
    d.id = 'other-dialog';
    d.setAttribute('aria-modal', 'true');
    document.body.appendChild(d);
  });
  oldest = { web: '99.0.0' };
  await page.clock.fastForward(31_000);
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect(page.locator('[data-deploy="too-old"]')).toBeVisible();
  await page.waitForTimeout(300);
  await expect(page.locator('[data-deploy="update"]'), 'DEPLOY UI: THE UPDATE IS ASKED OVER AN OPEN DIALOG').toHaveCount(0);
  await page.evaluate(() => document.getElementById('other-dialog')?.remove());
  await expect(page.locator('[data-deploy="update"]'), 'DEPLOY UI: THE UPDATE IS NEVER ASKED ONCE THE DIALOG CLOSES').toBeVisible();
});

test("an app the platform still serves is told nothing, another platform's oldest version aside", async ({ page }) => {
  await open(
    page,
    () => CURRENT,
    () => ({ ios: '99.0.0', android: '99.0.0', web: CURRENT }),
  );
  await page.waitForTimeout(500);
  await expect(page.locator('[data-deploy]'), 'DEPLOY UI: AN APP STILL SERVED IS STOPPED').toHaveCount(0);
});
