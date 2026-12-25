// k-user-prefs (b): the light/dark choice, and a list's list/cards choice, follow the person. Where the server keeps a person's preferences (the
// records API, `GET` and `PUT /v1/me/prefs`, mocked here), a person who chose dark on one device opens dark on another
// with nothing kept there; the switch keeps the choice with the person; the address's scheme still wins; a server that
// cannot answer leaves the device's choice. Checked at 375, 768 and 1440 px with no horizontal overflow.
import { expect, test, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, noErrors, open, WEB } from './util.ts';

const TENANT = 'northwind-care';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** How the mocked server answers: the read held until the test releases it, each write's delay and status in turn. */
type Pace = { holdRead?: boolean; writeMs?: number[]; writeStatus?: number[]; others?: Record<string, Record<string, string>> };
const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms));

/** The tenant in records mode; `kept` is what the server keeps for the person (a status: it cannot answer). */
async function setUp(page: Page, kept: Record<string, string> | number, pace: Pace = {}) {
  const files: any = loadTenant(TENANT);
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.context().route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const reads: string[] = [];
  const writes: unknown[] = [];
  let mine = typeof kept === 'number' ? {} : { ...kept };
  // other people of the tenant on the same device (by their token), each with what the server keeps for them
  const others: Record<string, Record<string, string>> = structuredClone(pace.others ?? {});
  const othersWrites: { token: string; change: unknown }[] = [];
  let n = 0;
  let answered = 0;
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.context().route('**/v1/**', async (route) => {
    const r = route.request();
    const path = new URL(r.url()).pathname;
    if (path === '/v1/me/prefs') {
      if (typeof kept === 'number') return json(route, kept, { code: 'internal.error', params: {} });
      const token = (r.headers().authorization ?? '').replace(/^Bearer /, '');
      if (token in others) {
        if (r.method() === 'GET') return json(route, 200, others[token]);
        const change = r.postDataJSON();
        othersWrites.push({ token, change });
        others[token] = { ...others[token], ...change };
        return json(route, 200, others[token]);
      }
      expect(r.headers().authorization, 'the read is the signed-in person\'s own').toBe(`Bearer ${pace.others ? ANA : 'tok-1'}`);
      if (r.method() === 'GET') {
        reads.push(path);
        const then = mine; // what the server held when the read arrived
        if (pace.holdRead) await held;
        return json(route, 200, then);
      }
      const i = n++;
      const change = r.postDataJSON();
      writes.push(change);
      await wait(pace.writeMs?.[i]);
      answered++;
      const status = pace.writeStatus?.[i] ?? 200;
      if (status !== 200) return json(route, status, { code: 'internal.error', params: {} });
      mine = { ...mine, ...change };
      return json(route, 200, mine);
    }
    if (path.startsWith('/v1/screens/')) return json(route, 503, {});
    if (path.startsWith('/v1/meta/')) return json(route, 404, {});
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { reads, writes, kept: () => mine, answered: () => answered, release: () => release(), others: () => others, othersWrites };
}

/** The app's own errors: the browser's resource lines for the mocked refusals (live screens, a failed read) are not. */
const own = (errors: string[]) => errors.filter((e) => !/Failed to load resource/.test(e));

/** A token naming its person (`sub`), as the server's are: the shell tells people apart by it. */
const jwt = (sub: string) => `x.${Buffer.from(JSON.stringify({ sub })).toString('base64url')}.y`;
const ANA = jwt('ana');
const BEN = jwt('ben');

/** A tab signed in as whoever the test last named (`test.who` on the device), Ana at first. */
async function openAs(page: Page) {
  await page.addInitScript((ana) => sessionStorage.setItem('s4.token', localStorage.getItem('test.who') ?? ana), ANA);
  return open(page, href(), false);
}
async function switchTo(page: Page, token: string) {
  await page.evaluate((t) => localStorage.setItem('test.who', t), token);
  await page.reload();
  await page.locator('.app[data-state="ready"]').waitFor();
}

const href = (extra = '') => `${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en${extra}#/page.team`;

async function openSignedIn(page: Page, extra = '') {
  // a signed-in tab: the token is in the tab, never in the address
  await page.addInitScript(() => sessionStorage.setItem('s4.token', 'tok-1'));
  return open(page, href(extra), false);
}

for (const width of [375, 768, 1440] as const) {
  test(`K-USER-PREFS web ${width}: a person who chose dark elsewhere opens dark on a new device`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { reads } = await setUp(page, { scheme: 'dark' });
    const errors = await openSignedIn(page);
    await expect(page.locator('.app'), 'K-USER-PREFS: THE KEPT SCHEME FOLLOWS THE PERSON').toHaveAttribute('data-scheme', 'dark');
    expect(reads.length, 'the preferences are read once').toBe(1);
    expect(await page.evaluate(() => localStorage.getItem('s4.scheme')), 'the device keeps it too').toBe('dark');
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'no horizontal overflow').toBeLessThanOrEqual(o.client);
    noErrors(own(errors));
  });
}

test('K-USER-PREFS web: the switch keeps the choice with the person, by keyboard', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { writes } = await setUp(page, {});
  const errors = await openSignedIn(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect(sw).toHaveAttribute('aria-checked', 'false');
  await sw.focus();
  await page.keyboard.press('Space');
  await expect(page.locator('.app')).toHaveAttribute('data-scheme', 'dark');
  await expect.poll(() => writes, { message: 'K-USER-PREFS: THE SWITCH KEEPS THE CHOICE WITH THE PERSON' }).toEqual([{ scheme: 'dark' }]);
  await page.keyboard.press('Space');
  await expect(page.locator('.app')).toHaveAttribute('data-scheme', 'light');
  await expect.poll(() => writes).toEqual([{ scheme: 'dark' }, { scheme: 'light' }]);
  noErrors(own(errors));
});

test('K-USER-PREFS web: the address scheme wins, and is not asked of the server', async ({ page }) => {
  const { reads } = await setUp(page, { scheme: 'dark' });
  const errors = await openSignedIn(page, '&scheme=light');
  await expect(page.locator('.app'), 'K-USER-PREFS: THE ADDRESS SCHEME WINS').toHaveAttribute('data-scheme', 'light');
  expect(reads, 'no read when the address sets it').toEqual([]);
  noErrors(own(errors));
});

test('K-USER-PREFS web: a server that cannot answer leaves the device choice', async ({ page }) => {
  await setUp(page, 500);
  await page.addInitScript(() => localStorage.setItem('s4.scheme', 'dark'));
  const errors = await openSignedIn(page);
  await page.waitForTimeout(300);
  await expect(page.locator('.app'), 'K-USER-PREFS: THE DEVICE CHOICE STAYS WITHOUT A SERVER ANSWER').toHaveAttribute('data-scheme', 'dark');
  noErrors(own(errors));
});

// rev8 round 1: a slow read never undoes the choice the person just made; two quick presses end on the last one at
// the server too; a choice the server did not keep wins at the next opening and is sent again.
test('K-USER-PREFS web: a slow read does not undo the choice just made', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const s = await setUp(page, { scheme: 'light' }, { holdRead: true });
  // opened by hand: the held read keeps the network busy, so the page is ready long before it is quiet
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
  page.on('console', (m) => m.type() === 'error' && errors.push(`console: ${m.text()}`));
  await page.addInitScript(() => sessionStorage.setItem('s4.token', 'tok-1'));
  await page.goto(href());
  await page.locator('.app[data-state="ready"]').waitFor({ timeout: 15_000 });
  await expect.poll(() => s.reads.length, { message: 'the read is on its way' }).toBe(1);
  await page.getByRole('button', { name: 'Account' }).click();
  await page.getByRole('menuitemcheckbox', { name: 'Dark mode' }).press('Enter');
  await expect(page.locator('.app')).toHaveAttribute('data-scheme', 'dark');
  await expect.poll(() => s.answered(), { message: 'the write answered' }).toBe(1);
  s.release(); // the read answers now, with what the server held before the press: light
  await page.waitForTimeout(500);
  await expect(page.locator('.app'), 'K-USER-PREFS: A SLOW READ KEEPS THE CHOICE JUST MADE').toHaveAttribute('data-scheme', 'dark');
  expect(await page.evaluate(() => localStorage.getItem('s4.scheme')), 'the device keeps the choice').toBe('dark');
  expect(s.kept(), 'the server keeps it').toEqual({ scheme: 'dark' });
  noErrors(own(errors));
});

test('K-USER-PREFS web: two quick presses end on the last one at the server', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await setUp(page, {}, { writeMs: [900, 50] });
  const errors = await openSignedIn(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect.poll(() => s.reads.length).toBe(1);
  await sw.focus();
  await page.keyboard.press('Space');
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  // the second press lands while the first write is still on its way (900 ms)
  await page.keyboard.press('Space');
  await expect(page.locator('.app')).toHaveAttribute('data-scheme', 'light');
  await expect.poll(() => s.answered(), { message: 'both writes answered' }).toBe(2);
  expect(s.kept(), 'K-USER-PREFS: THE SERVER KEEPS THE LAST PRESS').toEqual({ scheme: 'light' });
  noErrors(own(errors));
});

test('K-USER-PREFS web: a press waiting behind a kept write stays marked until its own is kept', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await setUp(page, {}, { writeMs: [1500, 1500] });
  const errors = await openSignedIn(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect.poll(() => s.reads.length).toBe(1);
  await sw.focus();
  await page.keyboard.press('Space');
  await expect(sw).toHaveAttribute('aria-checked', 'true');
  await page.keyboard.press('Space');
  const mark = () => page.evaluate(() => localStorage.getItem('s4.scheme.unsent:northwind-care/roles:coordinator'));
  await expect.poll(() => s.answered()).toBe(1); // dark is kept, light still waits
  expect(await mark(), 'K-USER-PREFS: A PRESS STILL WAITING STAYS MARKED').toBe('light');
  await expect.poll(() => s.answered()).toBe(2);
  await expect.poll(mark, { message: 'kept: no longer marked' }).toBeNull();
  noErrors(own(errors));
});

test('K-USER-PREFS web: a choice the server did not keep wins at the next opening and is sent again', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const s = await setUp(page, { scheme: 'light' }, { writeStatus: [500] });
  const errors = await openSignedIn(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect.poll(() => s.reads.length).toBe(1);
  await sw.focus();
  await page.keyboard.press('Space');
  await expect.poll(() => s.writes.length).toBe(1);
  await expect.poll(() => page.evaluate(() => localStorage.getItem('s4.scheme.unsent:northwind-care/roles:coordinator')), { message: 'marked unsent, for this person' }).toBe('dark');
  await page.reload();
  await expect.poll(() => s.reads.length).toBe(2);
  await page.waitForTimeout(300); // the read has answered light by now
  await expect(page.locator('.app'), 'K-USER-PREFS: AN UNSENT CHOICE WINS AT THE NEXT OPENING').toHaveAttribute('data-scheme', 'dark');
  await expect.poll(() => s.writes.length, { message: 'it is sent again' }).toBe(2);
  await expect.poll(() => s.kept()).toEqual({ scheme: 'dark' });
  await expect.poll(() => page.evaluate(() => localStorage.getItem('s4.scheme.unsent:northwind-care/roles:coordinator')), { message: 'kept now: no longer marked' }).toBeNull();
  noErrors(own(errors));
});

// rev8 round 2: the mark is the person's, never the device's: on a shared device another person's opening sends
// nothing of it; and it is set before the write, so a page closed before the answer still sends it again.
test('K-USER-PREFS web: on a shared device one person\'s unsent choice is never sent as another\'s', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await setUp(page, { scheme: 'light' }, { writeStatus: [500], others: { [BEN]: { scheme: 'light' } } });
  const errors = await openAs(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect.poll(() => s.reads.length).toBe(1);
  await sw.focus();
  await page.keyboard.press('Space'); // Ana: dark, the write fails
  await expect.poll(() => s.answered()).toBe(1);
  await switchTo(page, BEN); // Ben signs in on the same browser
  await expect(page.locator('.app'), 'Ben sees his own kept scheme').toHaveAttribute('data-scheme', 'light');
  await page.waitForTimeout(300);
  expect(s.othersWrites, "K-USER-PREFS: ANOTHER PERSON'S UNSENT CHOICE IS NOT SENT").toEqual([]);
  expect(s.others()[BEN]).toEqual({ scheme: 'light' });
  await switchTo(page, ANA); // Ana again: her choice wins and is sent with her own token
  await expect(page.locator('.app')).toHaveAttribute('data-scheme', 'dark');
  await expect.poll(() => s.kept(), { message: 'Ana\'s own choice is sent again' }).toEqual({ scheme: 'dark' });
  noErrors(own(errors));
});

test('K-USER-PREFS web: a page closed before the write answered sends the choice again', async ({ page: first }) => {
  let page = first;
  await page.setViewportSize({ width: 768, height: 900 });
  const s = await setUp(page, { scheme: 'light' }, { writeMs: [60_000] });
  const errors = await openSignedIn(page);
  const sw = page.locator('header.top').getByRole('switch', { name: 'Dark mode' });
  await expect.poll(() => s.reads.length).toBe(1);
  await sw.focus();
  await page.keyboard.press('Space');
  await expect.poll(() => s.writes.length).toBe(1); // on its way, never answered: the tab closes
  const context = page.context();
  await page.close({ runBeforeUnload: false });
  page = await context.newPage(); // the same browser, opened again
  await page.setViewportSize({ width: 768, height: 900 });
  errors.push(...(await openSignedIn(page)));
  await expect.poll(() => s.reads.length).toBe(2);
  await page.waitForTimeout(300); // the read has answered light by now
  await expect(page.locator('.app'), 'K-USER-PREFS: A CHOICE STILL ON ITS WAY IS KEPT AT THE NEXT OPENING').toHaveAttribute('data-scheme', 'dark');
  await expect.poll(() => s.writes.length, { message: 'it is sent again' }).toBe(2);
  noErrors(own(errors));
});

// A list with a view switch: the learners list (oakridge-tutoring) given `view_toggle`, records API mocked.
const LIST_TENANT = 'oakridge-tutoring';
const LIST_KEY = 'list_layout.page.learners.list';
const ROWS = Array.from({ length: 3 }, (_, i) => ({ id: `l${i}`, first_name: `Ana${i}`, last_name: `Martin${i}`, level: 'middle', mode: 'remote', status: 'active', created_at: '2026-09-01' }));

async function listSetUp(page: Page, kept: Record<string, string>) {
  const files: any = structuredClone(loadTenant(LIST_TENANT));
  const visit = (n: any): void => {
    if (!n || typeof n !== 'object') return;
    if (n.id === 'list' && n.block === 'table@2') Object.assign(n.props, { view_toggle: true, collapse: undefined, default_view: 'table' });
    for (const v of Object.values(n)) if (typeof v === 'object') visit(v);
  };
  visit(files.pages['page.learners']);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await page.route(`**/docs/${LIST_TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  const data = { tenant: LIST_TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/data/${LIST_TENANT}.json`, (route) => json(route, 200, data));
  const writes: unknown[] = [];
  let mine = { ...kept };
  await page.route('**/v1/**', (route) => {
    const r = route.request();
    const u = new URL(r.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (u.pathname === '/v1/me/prefs') {
      if (r.method() === 'GET') return json(route, 200, mine);
      writes.push(r.postDataJSON());
      mine = { ...mine, ...r.postDataJSON() };
      return json(route, 200, mine);
    }
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 3, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: 3, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.addInitScript(() => sessionStorage.setItem('s4.token', 'tok-1'));
  return { writes, go: () => open(page, `${WEB}/?tenant=${LIST_TENANT}&roles=manager&client=web-1&locale=en#/page.learners`, false) };
}

for (const width of [375, 768, 1440] as const) {
  test(`K-USER-PREFS web ${width}: a list opens as the person last chose, and the switch keeps their choice`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { writes, go } = await listSetUp(page, { [LIST_KEY]: 'cards' });
    const errors = await go();
    const list = page.locator('[data-node="list"]');
    await expect(list.locator('li.card').first(), 'K-USER-PREFS: THE LIST OPENS AS THE PERSON CHOSE').toBeVisible();
    const view = list.getByRole('group', { name: 'View' });
    const [table, cards] = [view.getByRole('button').nth(0), view.getByRole('button').nth(1)];
    await expect(cards).toHaveAttribute('aria-pressed', 'true');
    // the keyboard reaches the switch: focus the table view and press Enter
    await table.focus();
    await page.keyboard.press('Enter');
    await expect(table).toHaveAttribute('aria-pressed', 'true');
    await expect(list.locator('li.card')).toHaveCount(0);
    await expect.poll(() => writes, { message: 'K-USER-PREFS: THE LIST SWITCH KEEPS THE CHOICE WITH THE PERSON' }).toEqual([{ [LIST_KEY]: 'table' }]);
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'no horizontal overflow').toBeLessThanOrEqual(o.client);
    noErrors(own(errors));
  });
}
