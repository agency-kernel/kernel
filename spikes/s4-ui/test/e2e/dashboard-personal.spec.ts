// k-dashboard-personal: a dashboard each person arranges, kept with them. A test page's grid of four tiles (two only a
// coordinator reads, one only a carer, one both) declares `personal`: three tiles may be hidden, and a coordinator
// starts from a standard that leaves the invoices tile hidden. The records API is mocked, preferences included
// (`/v1/me/prefs`, one set per person, shared by every browser of the test). Checked at 375, 768 and 1440 px on the
// web and 375 on native, with no horizontal overflow.
import { expect, test, type Browser, type BrowserContext, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { DASH } from '../unit/dashboard-fixture.ts';
import { horizontalOverflow, NATIVE, noErrors, open, WEB } from './util.ts';

const TENANT = 'northwind-care';
const KEY = 'dashboard.page.dash.tiles';
const PERSONAL = { hideable: ['invoices', 'hours', 'left'], standard: { coordinator: [{ id: 'hours', size: 'large' }, { id: 'visits' }] } };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
/** A token naming its person (`sub`), as the server's are. */
const jwt = (sub: string) => `x.${Buffer.from(JSON.stringify({ sub })).toString('base64url')}.y`;
const ANA = jwt('ana');
const BEN = jwt('ben');
const ROWS: Record<string, unknown[]> = {
  kpi: [{ id: 'k1', label: 'Visits today', value: 42, visits_left: 4 }],
  invoice: [{ id: 'i1', number: 'NW-1', payer: 'A payer', amount: 4280, status: 'draft' }],
  party: [{ id: 'p1', display_name: 'Sam Rivera', hours_week: 31 }],
};

/** What the mocked server keeps: each person's preferences (by token), the writes, the records read. */
type Server = { prefs: Record<string, Record<string, string>>; writes: { who: string; change: Record<string, unknown> }[]; read: string[]; failWrites: number; failRead?: boolean; hold?: Promise<void>; writeMs?: number };
const server = (prefs: Record<string, Record<string, string>> = {}): Server => ({ prefs: structuredClone(prefs), writes: [], read: [], failWrites: 0 });
const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms));

async function setUp(ctx: BrowserContext, s: Server, who = ANA, dash: any = DASH(PERSONAL)) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.dash'] = dash;
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  await ctx.route(`**/docs/${TENANT}/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const page = parts.pop()!;
    const roles = parts.pop()!.split('+');
    const [clientId, locale] = parts.slice(-2);
    const client = core.clients.find((c) => c.id === clientId)!;
    return json(route, 200, compileScreen(bundle, { roles, size: size as any, client, locale, route: page }).doc);
  });
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await ctx.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await ctx.route('**/v1/**', async (route) => {
    const r = route.request();
    const u = new URL(r.url());
    const [, kind, entity] = u.pathname.split('/').filter(Boolean);
    // the native harness sends a bare `Bearer`: its person is ''
    const token = (r.headers().authorization ?? '').replace(/^Bearer ?/, '');
    if (u.pathname === '/v1/me/prefs') {
      const mine = (s.prefs[token] ??= {});
      if (r.method() === 'GET') {
        const then = structuredClone(mine);
        await s.hold;
        if (s.failRead) return json(route, 503, { code: 'internal.error', params: {} });
        return json(route, 200, then);
      }
      const change = r.postDataJSON();
      s.writes.push({ who: token, change });
      await wait(s.writeMs);
      if (s.failWrites > 0) return (s.failWrites--, json(route, 503, { code: 'internal.error', params: {} }));
      for (const [k, v] of Object.entries(change)) v === null ? delete mine[k] : (mine[k] = v as string);
      return json(route, 200, mine);
    }
    if (kind === 'records' && entity) s.read.push(entity);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return json(route, 404, {});
    if (kind === 'records' && entity in ROWS) return json(route, 200, { items: ROWS[entity], total: ROWS[entity].length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await ctx.addInitScript((t) => sessionStorage.setItem('s4.token', t), who);
}
const href = (base: string, roles: string, client = 'web-1', locale = 'en') => `${base}/?tenant=${TENANT}&roles=${roles}&client=${client}&locale=${locale}#/page.dash`;
const own = (errors: string[]) => errors.filter((e) => !/Failed to load resource/.test(e));
/** The tiles shown, in order. */
const order = (page: Page) => page.locator('[data-dashboard="tiles"] > .grid > [data-tile]').evaluateAll((els) => els.map((e) => e.getAttribute('data-tile')));
const spanOf = (page: Page, id: string) => page.locator(`[data-tile="${id}"]`).evaluate((e) => (e as HTMLElement).style.gridColumn);
async function noOverflow(page: Page) {
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'no horizontal overflow').toBeLessThanOrEqual(o.client);
}

for (const width of [375, 768, 1440] as const) {
  test(`K-DASH web ${width}: the standard of the role, arranged with the keyboard and kept with the person`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const s = server();
    await setUp(page.context(), s);
    const errors = await open(page, href(WEB, 'coordinator'), false);
    await expect.poll(() => order(page), { message: 'K-DASH: THE STANDARD OF THE ROLE' }).toEqual(['hours', 'visits']);
    expect(await spanOf(page, 'hours'), 'the standard size').toBe('span 12');
    expect(s.read, 'K-DASH: A HIDDEN TILE QUERY IS NOT READ').not.toContain('invoice');
    await noOverflow(page);

    const customise = page.getByRole('button', { name: 'Customise' });
    await customise.focus();
    await page.keyboard.press('Enter');
    const hours = page.getByRole('group', { name: 'Hours this week' });
    await expect(hours.getByRole('button', { name: 'Move earlier' })).toBeDisabled();
    await hours.getByRole('button', { name: 'Move later' }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(() => order(page)).toEqual(['visits', 'hours']);
    // the moved tile's controls keep the focus (its Move later is now off: its Move earlier takes it)
    await expect(hours.getByRole('button', { name: 'Move earlier' }), 'K-DASH: THE FOCUS STAYS ON THE MOVED TILE').toBeFocused();
    await expect(page.getByRole('status').filter({ hasText: 'place' })).toHaveText('Hours this week: place 2 of 2');
    // the hidden tile is listed, and shown again
    const hidden = page.getByRole('region', { name: 'Hidden tiles' });
    await expect(hidden.locator('[data-hidden]')).toHaveText([/Invoices/]);
    await hidden.getByRole('button', { name: 'Show' }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(() => order(page)).toEqual(['visits', 'hours', 'invoices']);
    await expect(page.getByRole('region', { name: 'Hidden tiles' })).toHaveCount(0);
    await expect.poll(() => s.read, { message: 'a shown tile reads its query' }).toContain('invoice');
    // a size, and a tile that may not be hidden has no Hide
    await page.getByRole('group', { name: 'Visits today' }).getByLabel('Size').selectOption('small');
    await expect(page.getByRole('group', { name: 'Visits today' }).getByRole('button', { name: 'Hide' }), 'K-DASH: A TILE THAT MAY NOT BE HIDDEN HAS NO HIDE').toHaveCount(0);
    await noOverflow(page);
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
    expect(s.writes, 'K-DASH: SAVE KEEPS THE LAYOUT WITH THE PERSON').toEqual([{ who: ANA, change: { [KEY]: '[["visits","s",1],["hours","l",1],["invoices","",1]]' } }]);
    expect(await spanOf(page, 'visits')).toBe(`span ${width === 375 || width === 768 ? 6 : width === 1440 ? 3 : 4}`);
    await noOverflow(page);
    noErrors(own(errors));
  });
}

test('K-DASH web 1440: a tile dragged onto another takes its place; Cancel drops the change', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = server();
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await page.getByRole('button', { name: 'Customise' }).click();
  // from the tile itself, below its controls
  const body = (id: string) => page.locator(`[data-tile="${id}"] > :not(.dash-controls)`).first();
  await body('visits').dragTo(body('hours'));
  await expect.poll(() => order(page), { message: 'K-DASH: A DRAG MOVES THE TILE' }).toEqual(['visits', 'hours']);
  await page.getByRole('button', { name: 'Cancel' }).click();
  await expect.poll(() => order(page), { message: 'CANCEL DROPS THE CHANGE' }).toEqual(['hours', 'visits']);
  await expect(page.getByRole('button', { name: 'Customise' })).toBeFocused();
  expect(s.writes).toEqual([]);
  noErrors(own(errors));
});

test('K-DASH web 1440: the same person sees their layout in a second browser; another person sees the standard', async ({ browser }) => {
  const s = server({ [ANA]: { [KEY]: '[["visits","s",1],["hours","",1]]' } });
  const tab = async (b: Browser, who: string) => {
    const ctx = await b.newContext({ viewport: { width: 1440, height: 900 } });
    await setUp(ctx, s, who);
    const page = await ctx.newPage();
    const errors = await open(page, href(WEB, 'coordinator'), false);
    return { page, errors, ctx };
  };
  const ana = await tab(browser, ANA);
  await expect.poll(() => order(ana.page), { message: 'K-DASH: THE KEPT LAYOUT IN ANOTHER BROWSER' }).toEqual(['visits', 'hours']);
  expect(await spanOf(ana.page, 'visits')).toBe('span 3');
  const ben = await tab(browser, BEN);
  await expect.poll(() => order(ben.page), { message: 'K-DASH: ANOTHER PERSON KEEPS THE STANDARD' }).toEqual(['hours', 'visits']);
  noErrors(own(ana.errors));
  noErrors(own(ben.errors));
  await ana.ctx.close();
  await ben.ctx.close();
});

test('K-DASH web 768: a kept layout never shows a tile the role may not read, nor reads its query', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  // what a coordinator's layout would hold, kept for a carer: the coordinator tiles shown first
  const s = server({ [ANA]: { [KEY]: '[["invoices","l",1],["visits","",1],["hours","",0],["left","",1]]' } });
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'carer'), false);
  await expect.poll(() => order(page), { message: 'K-DASH: A TILE THE ROLE MAY NOT READ NEVER SHOWS' }).toEqual(['left']);
  await expect(page.locator('[data-tile="invoices"], [data-tile="visits"]')).toHaveCount(0);
  expect(s.read.filter((e) => e === 'invoice'), 'K-DASH: ITS QUERY IS NOT READ').toEqual([]);
  // arranging lists only the reader's own tiles
  await page.getByRole('button', { name: 'Customise' }).click();
  await expect(page.getByRole('region', { name: 'Hidden tiles' }).locator('[data-hidden]')).toHaveText([/Hours this week/]);
  await noOverflow(page);
  noErrors(own(errors));
});

test('K-DASH web 375: Back to the standard removes the kept layout; a refused save says so and keeps the draft', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server({ [ANA]: { [KEY]: '[["visits","",1],["hours","",1],["invoices","",1]]' } });
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await expect.poll(() => order(page)).toEqual(['visits', 'hours', 'invoices']);
  await page.getByRole('button', { name: 'Customise' }).click();
  s.failWrites = 1;
  await page.getByRole('group', { name: 'Invoices' }).getByRole('button', { name: 'Hide' }).click();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('alert'), 'K-DASH: A REFUSED SAVE SAYS SO').toHaveText('Your layout was not kept. Try again.');
  await expect.poll(() => order(page), 'the draft stays').toEqual(['visits', 'hours']);
  await page.getByRole('button', { name: 'Back to the standard' }).click();
  await expect.poll(() => order(page), { message: 'K-DASH: BACK TO THE STANDARD' }).toEqual(['hours', 'visits']);
  expect(s.writes.at(-1)?.change, 'THE KEPT LAYOUT IS REMOVED').toEqual({ [KEY]: null });
  expect(s.prefs[ANA]).toEqual({});
  await noOverflow(page);
  noErrors(own(errors));
});

test('K-DASH native 375: the same arranging with pressables, kept with the person', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server();
  await setUp(page.context(), s);
  const errors = await open(page, href(NATIVE, 'coordinator'), true);
  const tiles = () => page.locator('[id^="tile-"]').evaluateAll((els) => els.map((e) => e.id.replace('tile-', '')));
  await expect.poll(tiles, { message: 'K-DASH NATIVE: THE STANDARD OF THE ROLE' }).toEqual(['hours', 'visits']);
  await page.getByRole('button', { name: 'Customise' }).click();
  await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Move later' }).click();
  await expect.poll(tiles).toEqual(['visits', 'hours']);
  await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Hide' }).click();
  await expect.poll(tiles).toEqual(['visits']);
  await page.getByRole('group', { name: 'Visits today' }).getByRole('radiogroup', { name: 'Size' }).getByRole('radio', { name: 'Large' }).click();
  await expect(page.getByRole('region', { name: 'Hidden tiles' }).getByRole('button', { name: 'Show Hours this week' })).toBeVisible();
  await noOverflow(page);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
  // the hidden tile keeps the size the standard gave it (the native harness signs in its own way: whose it is, is the web tests')
  expect(s.writes.map((w) => w.change), 'K-DASH NATIVE: SAVE KEEPS THE LAYOUT').toEqual([{ [KEY]: '[["visits","l",1],["hours","l",0],["invoices","",0]]' }]);
  noErrors(own(errors));
});

/** Every control of the arranging view inside the screen, and inside its own tile. */
async function controlsInside(page: Page, sel: string, cell: string) {
  const out = await page.evaluate(
    ({ sel, cell }) => {
      const w = document.documentElement.clientWidth;
      return [...document.querySelectorAll<HTMLElement>(sel)]
        .map((el) => {
          const r = el.getBoundingClientRect();
          const c = el.closest<HTMLElement>(cell)?.getBoundingClientRect();
          return { name: el.textContent ?? '', left: r.left, right: r.right, cellLeft: c?.left ?? 0, cellRight: c?.right ?? w, w };
        })
        .filter((x) => x.right > x.w + 0.5 || x.left < -0.5 || x.right > x.cellRight + 0.5 || x.left < x.cellLeft - 0.5);
    },
    { sel, cell },
  );
  return out;
}

test('K-DASH web 375: with every tile small, each control stays on the screen and in its tile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server({ [ANA]: { [KEY]: '[["visits","s",1],["hours","s",1],["invoices","s",1]]' } });
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await expect.poll(() => order(page)).toEqual(['visits', 'hours', 'invoices']);
  await page.getByRole('button', { name: 'Customise' }).click();
  expect(await controlsInside(page, '.dash-controls button, .dash-controls select, .dash-controls label', '[data-tile]'), 'K-DASH: EVERY CONTROL IN ITS TILE AT 375').toEqual([]);
  await noOverflow(page);
  noErrors(own(errors));
});

test('K-DASH native 375: with every tile small, each control stays on the screen and in its tile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server({ '': { [KEY]: '[["visits","s",1],["hours","s",1],["invoices","s",1]]' } });
  await setUp(page.context(), s);
  const errors = await open(page, href(NATIVE, 'coordinator'), true);
  // the kept layout is what shows (the standard holds Invoices hidden)
  await expect.poll(() => page.locator('[id^="tile-"]').evaluateAll((els) => els.map((e) => e.id.replace('tile-', ''))), { message: 'the kept layout is read' }).toEqual(['visits', 'hours', 'invoices']);
  await page.getByRole('button', { name: 'Customise' }).click();
  await expect(page.getByRole('group', { name: 'Visits today' })).toBeVisible();
  expect(await controlsInside(page, '[role="group"] [role="button"], [role="group"] [role="radio"]', '[id^="tile-"]'), 'K-DASH NATIVE: EVERY CONTROL IN ITS TILE AT 375').toEqual([]);
  noErrors(own(errors));
});

/** Where the focus is: the tile its control belongs to, or the control's own mark. */
const focusIn = (page: Page) =>
  page.evaluate(() => {
    const a = document.activeElement as HTMLElement | null;
    if (!a || a === document.body) return 'body';
    return a.closest('[data-tile]')?.getAttribute('data-tile') ?? a.closest('[id^="tile-"]')?.id.replace('tile-', '') ?? (a.hasAttribute('data-customise') ? 'customise' : a.textContent ?? 'somewhere');
  });

test('K-DASH web 1440: the focus is never lost: after Save, and after Customise with one tile and no move to make', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = server({ [ANA]: { [KEY]: '[["visits","",1],["hours","",0],["invoices","",0]]' } });
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await expect.poll(() => order(page)).toEqual(['visits']);
  await page.getByRole('button', { name: 'Customise' }).focus();
  await page.keyboard.press('Enter');
  expect(await focusIn(page), 'K-DASH: CUSTOMISE PUTS THE FOCUS IN THE ARRANGING').not.toBe('body');
  await page.getByRole('group', { name: 'Visits today' }).getByLabel('Size').selectOption('large');
  await page.getByRole('button', { name: 'Save' }).focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('button', { name: 'Customise' }), 'K-DASH: AFTER SAVE THE FOCUS IS ON CUSTOMISE').toBeFocused();
  noErrors(own(errors));
});

test('K-DASH native 375: the keyboard keeps the focus on the arranged tile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server();
  await setUp(page.context(), s);
  const errors = await open(page, href(NATIVE, 'coordinator'), true);
  await page.getByRole('button', { name: 'Customise' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => focusIn(page), { message: 'K-DASH NATIVE: CUSTOMISE PUTS THE FOCUS ON A TILE' }).toBe('hours');
  await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Move later' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => focusIn(page), { message: 'K-DASH NATIVE: THE FOCUS STAYS ON THE MOVED TILE' }).toBe('hours');
  await page.getByRole('button', { name: 'Cancel' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => focusIn(page), { message: 'K-DASH NATIVE: CANCEL GIVES THE FOCUS BACK TO CUSTOMISE' }).toBe('Customise');
  noErrors(own(errors));
});

test('K-DASH web 768: Customise waits for the kept layout, so an untouched draft never replaces it', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  let release = () => {};
  const s = server({ [ANA]: { [KEY]: '[["visits","",1],["invoices","",1],["hours","",1]]' } });
  s.hold = new Promise<void>((r) => (release = r));
  await setUp(page.context(), s);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
  // the page is ready while the kept layout is still on its way (no wait for a quiet network: the read is held)
  await page.goto(href(WEB, 'coordinator'));
  await page.locator('.app[data-state="ready"]').waitFor({ timeout: 15_000 });
  await expect.poll(() => order(page)).toEqual(['hours', 'visits']);
  await expect(page.getByRole('button', { name: 'Customise' }), 'K-DASH: NO CUSTOMISE BEFORE THE KEPT LAYOUT IS READ').toHaveCount(0);
  release();
  await expect.poll(() => order(page)).toEqual(['visits', 'invoices', 'hours']);
  await page.getByRole('button', { name: 'Customise' }).click();
  await expect(page.getByRole('button', { name: 'Save' }), 'an untouched draft has nothing to save').toBeDisabled();
  noErrors(own(errors));
});

test('K-DASH web 1440: a hidden tile is named on its Show; hiding says so; nothing changes while a save is on its way', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = server();
  await setUp(page.context(), s);
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await page.getByRole('button', { name: 'Customise' }).click();
  await expect(page.getByRole('region', { name: 'Hidden tiles' }).getByRole('button', { name: 'Show Invoices' }), 'K-DASH: SHOW NAMES ITS TILE').toBeVisible();
  await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Hide' }).click();
  await expect(page.getByRole('status').filter({ hasText: 'Hours' }), 'K-DASH: HIDING SAYS SO').toHaveText('Hours this week: hidden');
  s.writeMs = 1500;
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('button', { name: 'Cancel' }), 'K-DASH: NO CANCEL WHILE A SAVE IS ON ITS WAY').toBeDisabled();
  await expect(page.getByRole('group', { name: 'Visits today' }).getByRole('button', { name: 'Move later' })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
  expect(s.writes.length).toBe(1);
  noErrors(own(errors));
});

test('K-DASH web 768: the arranging speaks the reader language', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page.context(), server());
  const errors = await open(page, href(WEB, 'coordinator', 'web-1', 'fr'), false);
  await expect(page.getByRole('button', { name: 'Personnaliser' }), 'K-DASH: THE ARRANGING IN FRENCH').toBeVisible();
  noErrors(own(errors));
});

// Invoices is not on the compact size: a layout arranged on one size and narrowed, or saved on the narrow one
const NARROW = () => {
  const d: any = DASH(PERSONAL);
  d.layout.children[1].at = { compact: { hidden: true } };
  return d;
};

test('K-DASH web 1440 to 375: a tile the narrow size does not hold leaves the arranging, which goes on', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = server();
  await setUp(page.context(), s, ANA, NARROW());
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await page.getByRole('button', { name: 'Customise' }).click();
  await page.getByRole('region', { name: 'Hidden tiles' }).getByRole('button', { name: 'Show Invoices' }).click();
  await expect.poll(() => order(page)).toEqual(['hours', 'visits', 'invoices']);
  await page.setViewportSize({ width: 375, height: 900 });
  await expect.poll(() => order(page), { message: 'K-DASH: THE ARRANGING GOES ON WITHOUT THE TILE' }).toEqual(['hours', 'visits']);
  await page.getByRole('group', { name: 'Visits today' }).getByRole('button', { name: 'Move earlier' }).click();
  await expect.poll(() => order(page)).toEqual(['visits', 'hours']);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
  // what was arranged on the wide size is kept too
  expect(s.writes.map((w) => w.change[KEY])).toEqual(['[["visits","",1],["hours","l",1],["invoices","",1]]']);
  noErrors(own(errors));
});

test('K-DASH web 375: Save on a size keeps what is kept for the tiles that size does not hold', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = server({ [ANA]: { [KEY]: '[["invoices","l",1],["visits","",1],["hours","",1]]' } });
  await setUp(page.context(), s, ANA, NARROW());
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await expect.poll(() => order(page)).toEqual(['visits', 'hours']);
  await page.getByRole('button', { name: 'Customise' }).click();
  await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Move earlier' }).click();
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
  expect(s.writes.map((w) => w.change[KEY]), 'K-DASH: SAVE KEEPS THE TILES THIS SIZE DOES NOT HOLD').toEqual(['[["invoices","l",1],["hours","",1],["visits","",1]]']);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.reload();
  await expect.poll(() => order(page), { message: 'the wide size as kept' }).toEqual(['invoices', 'hours', 'visits']);
  expect(await spanOf(page, 'invoices')).toBe('span 12');
  noErrors(own(errors));
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`K-DASH ${name} 1440: a move steps over a hidden tile, at once`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const s = server({ [name === 'web' ? ANA : '']: { [KEY]: '[["visits","",1],["invoices","",1],["hours","",1]]' } });
    await setUp(page.context(), s);
    const errors = await open(page, href(base, 'coordinator'), name === 'native');
    await page.getByRole('button', { name: 'Customise' }).click();
    await page.getByRole('group', { name: 'Invoices' }).getByRole('button', { name: 'Hide' }).click();
    if (name === 'web') await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Move earlier' }).click();
    else await page.getByRole('group', { name: 'Visits today' }).getByRole('button', { name: 'Move later' }).click();
    await expect(page.getByRole('status').filter({ hasText: 'place' }), `K-DASH ${name}: ONE PRESS MOVES PAST A HIDDEN TILE`).toHaveText(name === 'web' ? 'Hours this week: place 1 of 2' : 'Visits today: place 2 of 2');
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
    const kept = JSON.parse(s.writes[0].change[KEY] as string).filter((e: any) => e[2]).map((e: any) => e[0]);
    expect(kept, `K-DASH ${name}: THE ORDER KEPT`).toEqual(['hours', 'visits']);
    noErrors(own(errors));
  });

test('K-DASH web 768: when the kept layout cannot be read, nothing can replace it', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const s = server({ [ANA]: { [KEY]: '[["visits","s",1],["invoices","l",1],["hours","",0]]' } });
  s.failRead = true;
  await setUp(page.context(), s);
  const read = page.waitForResponse((r) => r.url().endsWith('/v1/me/prefs') && r.request().method() === 'GET');
  const errors = await open(page, href(WEB, 'coordinator'), false);
  await read;
  await expect.poll(() => order(page)).toEqual(['hours', 'visits']);
  await page.waitForTimeout(400);
  expect(await page.getByRole('button', { name: 'Customise' }).count(), 'K-DASH: NO CUSTOMISE WITHOUT THE KEPT LAYOUT').toBe(0);
  expect(s.writes).toEqual([]);
  noErrors(own(errors));
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`K-DASH ${name} 375 to 1440: arranging opened on the narrow size and widened keeps the kept choice`, async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 900 });
    const s = server({ [name === 'web' ? ANA : '']: { [KEY]: '[["invoices","l",1],["visits","",1],["hours","",1]]' } });
    await setUp(page.context(), s, ANA, NARROW());
    const errors = await open(page, href(base, 'coordinator'), name === 'native');
    const tiles = () => (name === 'web' ? order(page) : page.locator('[id^="tile-"]').evaluateAll((els) => els.map((e) => e.id.replace('tile-', ''))));
    await expect.poll(tiles).toEqual(['visits', 'hours']);
    await page.getByRole('button', { name: 'Customise' }).click();
    await page.setViewportSize({ width: 1440, height: 900 });
    await expect.poll(tiles, { message: `K-DASH ${name}: WIDENED, THE KEPT TILE SHOWS` }).toEqual(['invoices', 'visits', 'hours']);
    await expect(page.getByRole('button', { name: 'Save' }), 'nothing changed: no Save').toBeDisabled();
    await page.getByRole('group', { name: 'Hours this week' }).getByRole('button', { name: 'Move earlier' }).click();
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByRole('button', { name: 'Customise' })).toBeVisible();
    expect(s.writes.map((w) => w.change[KEY]), `K-DASH ${name}: SAVE AFTER WIDENING KEEPS THE KEPT CHOICE`).toEqual(['[["invoices","l",1],["hours","",1],["visits","",1]]']);
    noErrors(own(errors));
  });
