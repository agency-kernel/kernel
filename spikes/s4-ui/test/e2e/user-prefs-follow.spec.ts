// k-user-prefs DONE: the person's choices follow them to another browser, and another person never gets them. Look (the
// light/dark switch), a list's list or cards choice (`list_layout`) and its filters: filters are not preferences, a
// person keeps them as a saved view (crates/kernel/src/user_prefs.rs, `views`). Ana chooses in one browser at 1440 px;
// then a second browser of Ana, and Ben's, open at 375, 768 and 1440 px. The records API is mocked as the kernel keeps
// both: each person's preferences and their own saved views (one set per token, shared by every browser of the test).
import { expect, test, type Browser, type BrowserContext, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { horizontalOverflow, noErrors, open, WEB } from './util.ts';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const jwt = (sub: string) => `x.${Buffer.from(JSON.stringify({ sub })).toString('base64url')}.y`;
const ANA = jwt('ana');
const BEN = jwt('ben');
const ROWS = Array.from({ length: 3 }, (_, i) => ({ id: `l${i}`, first_name: `Ana${i}`, last_name: `Martin${i}`, level: 'middle', mode: 'remote', status: 'active', created_at: '2026-09-01' }));
/** A filter panel over the list (its chips filter `level`), as a page gives one. */
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', presentation: 'inline', fields: [{ field: 'level', kind: 'chips' }] } };

/** What the mocked server keeps, by token: preferences and saved views; and every learner list read, by token. */
type Server = { prefs: Record<string, Record<string, string>>; views: Record<string, { id: string; name: string; definition: unknown; mine: boolean }[]>; lists: { who: string; q: URLSearchParams }[] };
const server = (): Server => ({ prefs: {}, views: {}, lists: [] });

async function browserOf(browser: Browser, s: Server, who: string, width: number): Promise<{ ctx: BrowserContext; page: Page; errors: string[] }> {
  const ctx = await browser.newContext({ viewport: { width, height: 900 } });
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any): void => {
    if (!n || typeof n !== 'object') return;
    if (n.id === 'list' && n.block === 'table@2') Object.assign(n.props, { view_toggle: true, collapse: undefined, default_view: 'table' });
    for (const v of Object.values(n)) if (typeof v === 'object') visit(v);
  };
  visit(files.pages['page.learners']);
  files.pages['page.learners'].layout.children.unshift(structuredClone(PANEL));
  // the shell's light/dark switch, as a tenant turns it on
  files.navigation.scheme_switch = true;
  const { bundle, errors: built } = buildBundle(core, files);
  expect(built).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  await ctx.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await ctx.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await ctx.route('**/v1/**', (route) => {
    const r = route.request();
    const u = new URL(r.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    const token = (r.headers().authorization ?? '').replace(/^Bearer ?/, '');
    if (u.pathname === '/v1/me/prefs') {
      const mine = (s.prefs[token] ??= {});
      if (r.method() === 'GET') return json(route, 200, mine);
      for (const [k, v] of Object.entries(r.postDataJSON())) v === null ? delete mine[k] : (mine[k] = v as string);
      return json(route, 200, mine);
    }
    if (kind === 'views') {
      const mine = (s.views[token] ??= []);
      if (r.method() === 'POST') {
        const v = { id: `v${Object.values(s.views).flat().length + 1}`, ...r.postDataJSON(), mine: true };
        mine.push(v);
        return json(route, 200, v);
      }
      return json(route, 200, { items: mine });
    }
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 3, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      s.lists.push({ who: token, q: u.searchParams });
      return json(route, 200, { items: ROWS, total: 3, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await ctx.addInitScript((t) => sessionStorage.setItem('s4.token', t), who);
  const page = await ctx.newPage();
  const errors = await open(page, `${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`, false);
  return { ctx, page, errors };
}

const own = (errors: string[]) => errors.filter((e) => !/Failed to load resource/.test(e));
const viewSwitch = (page: Page) => page.locator('[data-node="list"]').getByRole('group', { name: 'View' });
const views = (page: Page) => page.getByRole('region', { name: 'Saved views' }).getByLabel('Saved views');
const LEVEL = JSON.stringify({ field: 'level', op: 'in', values: ['middle'] });

for (const width of [375, 768, 1440] as const)
  test(`K-USER-PREFS FOLLOW web ${width}: a second browser shows the person's choices; another person gets none of them`, async ({ browser }) => {
    const s = server();
    // Ana chooses, in one browser: dark, cards, and a filter she keeps as a view
    const a = await browserOf(browser, s, ANA, 1440);
    await a.page.locator('header.top').getByRole('switch', { name: 'Dark mode' }).click();
    await expect(a.page.locator('.app')).toHaveAttribute('data-scheme', 'dark');
    await viewSwitch(a.page).getByRole('button').nth(1).click();
    await expect(a.page.locator('[data-node="list"] li.card').first()).toBeVisible();
    await a.page.getByRole('region', { name: 'Find learners' }).getByRole('button', { name: 'middle' }).click();
    await expect.poll(() => s.lists.filter((l) => l.who === ANA).at(-1)?.q.get('filter')).toBe(LEVEL);
    const saved = a.page.getByRole('region', { name: 'Saved views' });
    await saved.getByLabel('View name').fill('Middle years');
    await saved.getByRole('button', { name: 'Save view' }).click();
    await expect.poll(() => s.views[ANA]?.length ?? 0, { message: 'the view is kept with Ana' }).toBe(1);
    await expect.poll(() => s.prefs[ANA], { message: 'her look and her list choice are kept with her' }).toMatchObject({ scheme: 'dark', 'list_layout.page.learners.list': 'cards' });
    noErrors(own(a.errors));
    await a.ctx.close();

    // a second browser of Ana's, nothing kept on it: her choices
    const b = await browserOf(browser, s, ANA, width);
    await expect(b.page.locator('.app'), 'K-USER-PREFS FOLLOW: THE LOOK FOLLOWS THE PERSON').toHaveAttribute('data-scheme', 'dark');
    await expect(viewSwitch(b.page).getByRole('button').nth(1), 'K-USER-PREFS FOLLOW: THE LIST CHOICE FOLLOWS THE PERSON').toHaveAttribute('aria-pressed', 'true');
    await expect(b.page.locator('[data-node="list"] li.card').first()).toBeVisible();
    await expect(views(b.page).locator('option', { hasText: 'Middle years' }), 'K-USER-PREFS FOLLOW: HER FILTER FOLLOWS HER AS HER VIEW').toHaveCount(1);
    // by keyboard only: Tab reaches the picker, and an arrow key chooses the view; the list is read with its filter
    for (let i = 0; i < 40 && !(await views(b.page).evaluate((e) => e === document.activeElement)); i++) await b.page.keyboard.press('Tab');
    await expect(views(b.page), 'K-USER-PREFS FOLLOW: TAB REACHES THE SAVED VIEWS').toBeFocused();
    await b.page.keyboard.press('ArrowDown');
    await expect(views(b.page).locator('option:checked'), 'K-USER-PREFS FOLLOW: THE KEYBOARD CHOOSES HER VIEW').toHaveText('Middle years');
    await expect.poll(() => s.lists.filter((l) => l.who === ANA).at(-1)?.q.get('filter'), { message: 'the view filters the list' }).toBe(LEVEL);
    const ob = await horizontalOverflow(b.page);
    expect(ob.scroll, `no overflow at ${width}`).toBeLessThanOrEqual(ob.client);
    noErrors(own(b.errors));
    await b.ctx.close();

    // Ben, on his own browser: none of Ana's choices
    const c = await browserOf(browser, s, BEN, width);
    await expect(viewSwitch(c.page).getByRole('button').nth(0), 'the standard list').toHaveAttribute('aria-pressed', 'true');
    await expect(c.page.locator('.app'), 'K-USER-PREFS FOLLOW: ANOTHER PERSON KEEPS THEIR OWN LOOK').toHaveAttribute('data-scheme', 'light');
    await expect(c.page.locator('[data-node="list"] li.card'), 'K-USER-PREFS FOLLOW: ANOTHER PERSON KEEPS THEIR OWN LIST CHOICE').toHaveCount(0);
    await expect(views(c.page).locator('option', { hasText: 'Middle years' }), 'K-USER-PREFS FOLLOW: ANOTHER PERSON SEES NOT HER VIEW').toHaveCount(0);
    expect(s.lists.filter((l) => l.who === BEN).every((l) => !l.q.get('filter')), 'his list is read unfiltered').toBe(true);
    const oc = await horizontalOverflow(c.page);
    expect(oc.scroll, `no overflow at ${width}`).toBeLessThanOrEqual(oc.client);
    noErrors(own(c.errors));
    await c.ctx.close();
  });
