// f-bo-list-tools part 1: table@2 `remember: session`. The learners list (oakridge-tutoring, records API mocked) is
// given `remember: session`; the reader searches, sorts and goes to page 2, leaves for another page and comes back:
// the list is as they left it, and the next read asks for it. Another person in the same tab starts fresh. Checked
// at 375, 768 and 1440 px, with no horizontal overflow.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = Array.from({ length: 10 }, (_, i) => ({ id: `l${i}`, first_name: `Ana${i}`, last_name: `Martin${i}`, level: 'middle', mode: 'remote', status: 'active', created_at: '2026-09-01' }));

function withRemember(files: any, on: boolean | 'chips' = true) {
  if (!on) return files;
  const walk = (n: any): void => {
    if (!n || typeof n !== 'object') return;
    if (n.id === 'list' && n.block === 'table@2') Object.assign(n.props, { remember: 'session' }, on === 'chips' ? { search: { ...n.props.search, chips: true } } : {});
    for (const v of Object.values(n)) if (typeof v === 'object') walk(v);
  };
  walk(files.pages['page.learners']);
  return files;
}

/** G-PCW-25: a filter panel over the list, first on the page (its chips filter `level`). */
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', presentation: 'inline', fields: [{ field: 'level', kind: 'chips' }] } };

async function setUp(page: Page, roles = 'manager', remember: boolean | 'chips' = true, panel: false | true | string[] = false, noBar = false) {
  const files: any = withRemember(structuredClone(loadTenant(TENANT)), remember);
  // rev6 #206: the page without its filter bar, its saved views left
  if (noBar) files.pages['page.learners'].layout.children = files.pages['page.learners'].layout.children.filter((n: any) => n.block !== 'filter-bar@1');
  if (panel) {
    const kids = files.pages['page.learners'].layout.children;
    const p: any = structuredClone(PANEL);
    if (Array.isArray(panel)) {
      // rev6 #195 MUST 1: a second list of the same learners, not remembered, read 5 at a time (told apart by `limit`)
      p.props.targets = panel;
      const list = files.pages['page.learners'].layout;
      let other: any;
      const find = (n: any) => {
        if (!n || typeof n !== 'object' || other) return;
        if (n.id === 'list' && n.block === 'table@2') other = structuredClone(n);
        for (const v of Object.values(n)) if (typeof v === 'object') find(v);
      };
      find(list);
      delete other.props.remember;
      other.id = 'other';
      other.props.page_size = 5;
      kids.push(other);
    }
    kids.unshift(p);
  }
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: roles.split('+'), size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const lists: URLSearchParams[] = [];
  const state = { total: 25 };
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      // the kernel's operator table, which the panel's widgets need
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'views') return json(route, 200, { items: [{ id: 'v-all', name: 'Everyone', definition: {} }, { id: 'v-mid', name: 'Middle years', definition: { filter: { field: 'level', op: 'in', values: ['middle'] } } }] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 25, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      lists.push(u.searchParams);
      const offset = Number(u.searchParams.get('offset') ?? 0);
      return json(route, 200, { items: offset < state.total ? ROWS.slice(0, Math.min(10, state.total - offset)) : [], total: state.total, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { lists, state, go: (to: string) => page.goto(`${WEB}/?tenant=${TENANT}&roles=${roles}&client=web-1&locale=en#/${to}`) };
}

const noOverflow = async (page: Page) =>
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 'no horizontal overflow').toBeLessThanOrEqual(0);

for (const width of [375, 768, 1440] as const)
  test(`list-remember: at ${width} px the list is as the reader left it after another page`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { lists, go } = await setUp(page);
    await go('page.learners');
    const search = page.locator('[data-node="list"] input[type="search"]');
    await search.fill('mart');
    await expect.poll(() => lists.at(-1)?.get('q')).toBe('mart');
    await page.locator('[data-node="list"]').getByRole('button', { name: /^Next/ }).first().click();
    await expect.poll(() => lists.at(-1)?.get('offset')).toBe('10');
    await noOverflow(page);
    // away and back, in the same tab
    await page.evaluate(() => (location.hash = '#/page.sessions'));
    await expect(page.locator('[data-node="list"] input[type="search"]')).toHaveCount(0);
    const before = lists.length;
    await page.evaluate(() => (location.hash = '#/page.learners'));
    await expect(page.locator('[data-node="list"] input[type="search"]'), 'REMEMBER: THE SEARCH IS KEPT').toHaveValue('mart');
    await expect.poll(() => lists.slice(before).at(-1)?.get('offset'), { message: 'REMEMBER: THE PAGE IS KEPT AND READ AGAIN' }).toBe('10');
    expect(lists.slice(before).at(-1)?.get('q')).toBe('mart');
    await noOverflow(page);
  });

test('list-remember: another person in the same tab starts with a fresh list', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const a = await setUp(page, 'manager');
  await a.go('page.learners');
  await page.locator('[data-node="list"] input[type="search"]').fill('mart');
  await expect.poll(() => a.lists.at(-1)?.get('q')).toBe('mart');
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  const b = await setUp(page, 'coordinator');
  await b.go('page.learners');
  await page.reload();
  await expect(page.locator('[data-node="list"] input[type="search"]')).toBeVisible();
  await expect(page.locator('[data-node="list"] input[type="search"]'), 'REMEMBER: ANOTHER PERSON STARTS FRESH').toHaveValue('');
});

test('list-remember: the kept search is reached by keyboard and named for screen readers', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { go } = await setUp(page);
  await go('page.learners');
  const search = page.getByRole('searchbox').first();
  await search.focus();
  await page.keyboard.type('ana');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(page.locator('[data-node="list"] input[type="search"]')).toHaveCount(0);
  await page.evaluate(() => (location.hash = '#/page.learners'));
  const back = page.getByRole('searchbox').first();
  await expect(back).toHaveValue('ana');
  await expect(back).toHaveAccessibleName(/.+/);
});

test('list-remember: a list without `remember` keeps nothing', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page, 'manager', false);
  await go('page.learners');
  await page.locator('[data-node="list"] input[type="search"]').fill('mart');
  await expect.poll(() => lists.at(-1)?.get('q')).toBe('mart');
  const kept = await page.evaluate(() => Object.keys(sessionStorage).filter((k) => k.startsWith('s4.remember.')));
  expect(kept, 'REMEMBER: ONLY WHEN ASKED (nothing written)').toEqual([]);
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(page.locator('[data-node="list"] input[type="search"]')).toHaveCount(0);
  await page.evaluate(() => (location.hash = '#/page.learners'));
  await expect(page.locator('[data-node="list"] input[type="search"]'), 'REMEMBER: ONLY WHEN ASKED').toHaveValue('');
});

// rev8 #51 MUST 1: a kept page past the end of a list that shrank while the reader was away goes to the last page.
test('list-remember: a kept page past the end of a list that shrank goes to its last page', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, state, go } = await setUp(page);
  await go('page.learners');
  await page.locator('[data-node="list"]').getByRole('button', { name: /^Next/ }).first().click();
  await expect.poll(() => lists.at(-1)?.get('offset')).toBe('10');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(page.locator('[data-node="list"] input[type="search"]')).toHaveCount(0);
  state.total = 3;
  await page.evaluate(() => (location.hash = '#/page.learners'));
  await expect.poll(() => lists.at(-1)?.get('offset'), { message: 'REMEMBER: A PAGE PAST THE END GOES TO THE LAST PAGE' }).toBe('0');
  await expect(page.locator('[data-node="list"]').getByText('Martin0').first()).toBeVisible();
});

// rev8 #51 MUST 2: a kept sort is handed to the page state, so a saved view without a sort clears it.
test('list-remember: a kept sort is cleared by a saved view without a sort', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page);
  await go('page.learners');
  await page.locator('[data-node="list"]').getByRole('button', { name: /Last name/ }).first().click();
  await expect.poll(() => lists.at(-1)?.get('sort')).toContain('last_name');
  await page.reload();
  await expect.poll(() => lists.at(-1)?.get('sort'), { message: 'REMEMBER: THE SORT IS KEPT' }).toContain('last_name');
  await page.getByRole('combobox', { name: 'Saved views' }).selectOption({ label: 'Everyone' });
  await expect.poll(() => lists.at(-1)?.get('sort') ?? '', { message: 'REMEMBER: A KEPT SORT CAN BE CLEARED' }).toBe('');
});

// G-PCW-25: a remembered list keeps the filters its panel or filter bar set (page state) with its own controls, and
// gives them back to both: the panel shows what narrows the list, the next read asks for it, the kept page stays.
const LEVEL = { field: 'level', op: 'in', values: ['middle'] };
/** Leaves the page and comes back by a link that holds no place of the list, with the page's own state gone: only the
 *  tab's memory of the list is left (a reload would find its place in the address, ds-paging-web). */
async function comeBack(page: Page) {
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(page.locator('[data-node="list"] input[type="search"]')).toHaveCount(0);
  await page.reload();
  await page.evaluate(() => (location.hash = '#/page.learners'));
}
const filterOf = (l: URLSearchParams | undefined) => JSON.parse(l?.get('filter') || 'null');
for (const width of [375, 768, 1440] as const)
  test(`list-remember: G-PCW-25 THE PANEL'S FILTER IS KEPT WITH THE LIST at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { lists, go } = await setUp(page, 'manager', true, true);
    await go('page.learners');
    const panel = page.getByRole('region', { name: 'Find learners' });
    // the keyboard presses a chip
    await panel.getByRole('button', { name: 'middle' }).focus();
    await page.keyboard.press('Space');
    await expect.poll(() => filterOf(lists.at(-1))).toEqual(LEVEL);
    await page.locator('[data-node="list"]').getByRole('button', { name: /^Next/ }).first().click();
    await expect.poll(() => lists.at(-1)?.get('offset')).toBe('10');
    const before = lists.length;
    await comeBack(page);
    await expect.poll(() => filterOf(lists.slice(before).at(-1)), { message: 'G-PCW-25: THE LIST IS READ WITH THE KEPT FILTER' }).toEqual(LEVEL);
    await expect(panel.getByRole('button', { name: 'middle' }), 'G-PCW-25: THE PANEL SHOWS THE KEPT FILTER').toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('[data-node="filters"]'), 'the filter bar reads it too').toHaveAttribute('data-filter', JSON.stringify(LEVEL));
    expect(lists.slice(before).every((l) => filterOf(l)?.field === 'level'), 'G-PCW-25: NEVER READ WITHOUT THE KEPT FILTER').toBe(true);
    expect(lists.slice(before).at(-1)?.get('offset'), 'G-PCW-25: THE KEPT PAGE STAYS WITH THE KEPT FILTER').toBe('10');
    await noOverflow(page);
  });

test('list-remember: G-PCW-25 a cleared filter stays cleared, and a list without remember keeps none', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page, 'manager', true, true);
  await go('page.learners');
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('button', { name: 'middle' }).click();
  await expect.poll(() => filterOf(lists.at(-1))).toEqual(LEVEL);
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(() => filterOf(lists.at(-1))).toBe(null);
  await page.reload();
  await expect(panel.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(() => lists.length).toBeGreaterThan(2);
  expect(filterOf(lists.at(-1)), 'cleared: none kept').toBe(null);
});

// ds-paging-web: its address keeps it for a reload; the page opened anew, without that address, starts fresh.
test('list-remember: G-PCW-25 a list without remember keeps no panel filter', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page, 'manager', false, true);
  await go('page.learners');
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('button', { name: 'middle' }).click();
  await expect.poll(() => filterOf(lists.at(-1))).toEqual(LEVEL);
  await page.reload();
  await expect(panel.getByRole('button', { name: 'middle' }), 'A RELOAD OPENS THE SAME ADDRESS').toHaveAttribute('aria-pressed', 'true');
  await page.evaluate(() => (location.hash = '#/page.sessions'));
  await expect(panel).toHaveCount(0);
  await page.reload(); // the page's own state goes; only an address or a memory could bring the filter back
  await page.evaluate(() => (location.hash = '#/page.learners'));
  const before = lists.length;
  await expect(panel.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(() => lists.length).toBeGreaterThan(before);
  expect(filterOf(lists.at(-1))).toBe(null);
});

// rev6 #195 MUST 1: a panel over two lists, one remembered and one not, in both orders of its targets: after a reload
// the panel and both lists agree (the kept filter is given back to every list the panel sets).
for (const targets of [['list', 'other'], ['other', 'list']])
  test(`list-remember: G-PCW-25 A PANEL OVER ${targets.join(' AND ')} AGREES WITH BOTH LISTS AFTER A RELOAD`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { lists, go } = await setUp(page, 'manager', true, targets);
    await go('page.learners');
    const panel = page.getByRole('region', { name: 'Find learners' });
    await panel.getByRole('button', { name: 'middle' }).click();
    const kept = (l: URLSearchParams) => l.get('limit') !== '5';
    await expect.poll(() => filterOf(lists.filter(kept).at(-1))).toEqual(LEVEL);
    await expect.poll(() => filterOf(lists.filter((l) => !kept(l)).at(-1))).toEqual(LEVEL);
    const before = lists.length;
    await comeBack(page);
    await expect.poll(() => filterOf(lists.slice(before).filter(kept).at(-1))).toEqual(LEVEL);
    await expect(panel.getByRole('button', { name: 'middle' }), 'G-PCW-25: THE PANEL AGREES AFTER A RELOAD').toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => filterOf(lists.slice(before).filter((l) => !kept(l)).at(-1)), { message: 'G-PCW-25: EVERY LIST THE PANEL SETS GETS THE KEPT FILTER' }).toEqual(LEVEL);
  });

// rev6 #195 MUST 2b: a filter that came back with the list can be cleared, and stays cleared.
test('list-remember: G-PCW-25 A FILTER THAT CAME BACK CAN BE CLEARED', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page, 'manager', true, true);
  await go('page.learners');
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('button', { name: 'middle' }).click();
  await expect.poll(() => filterOf(lists.at(-1))).toEqual(LEVEL);
  await page.reload();
  await expect(panel.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'true');
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(() => filterOf(lists.at(-1)), { message: 'G-PCW-25: A FILTER THAT CAME BACK CAN BE CLEARED' }).toBe(null);
  await expect(panel.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'false');
});

// rev6 #206 MUST: saved views target the list too, but a view's filter alone is not kept: on a page with saved views
// and no filter bar or panel, a reload reads the list unfiltered and the picker says "No view", as they agree.
test('list-remember: G-PCW-25 A SAVED VIEW\'S FILTER ALONE IS NOT KEPT', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { lists, go } = await setUp(page, 'manager', true, false, true);
  await go('page.learners');
  const picker = page.getByRole('combobox', { name: 'Saved views' });
  await picker.selectOption({ label: 'Middle years' });
  await expect.poll(() => filterOf(lists.at(-1))).toEqual(LEVEL);
  await page.waitForTimeout(300);
  const before = lists.length;
  await page.reload();
  await expect.poll(() => lists.length).toBeGreaterThan(before);
  await page.waitForTimeout(300);
  expect(lists.slice(before).map(filterOf), 'G-PCW-25: A SAVED VIEW\'S FILTER ALONE IS NOT KEPT').toEqual(lists.slice(before).map(() => null));
});

// RULE-LST-004: searches kept as chips; what any of them finds is listed (the server's side: crates/server/tests/people.rs)
for (const width of [375, 1440] as const)
  test(`search chips at ${width} px: Enter keeps a search, its chip takes it back, and the list is found again as it was`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { lists, go } = await setUp(page, 'manager', 'chips');
    await go('page.learners');
    const box = page.locator('[data-node="list"] input[type="search"]');
    const chips = page.getByRole('list', { name: 'Searches' }).getByRole('button');
    await box.fill('mart');
    await box.press('Enter');
    await expect(box).toHaveValue('');
    await box.fill('ana b');
    await expect.poll(() => lists.at(-1)?.get('q'), { message: 'SEARCH CHIPS: THE CHIP AND THE TEXT ARE NOT BOTH ASKED FOR' }).toBe('mart\nana b');
    await box.press('Enter');
    await expect(chips).toHaveText(['mart', 'ana b']);
    await noOverflow(page);
    await page.evaluate(() => (location.hash = '#/page.sessions'));
    await expect(page.getByRole('list', { name: 'Searches' })).toHaveCount(0);
    await page.goBack();
    await expect(chips, 'SEARCH CHIPS: LOST ON THE WAY BACK').toHaveText(['mart', 'ana b']);
    await page.getByRole('button', { name: 'Remove search: mart' }).click();
    await expect(box).toBeFocused();
    await expect.poll(() => lists.at(-1)?.get('q')).toBe('ana b\n');
    await box.press('Backspace');
    await expect(chips).toHaveCount(0);
    await expect.poll(() => lists.at(-1)?.get('q') ?? '').toBe('');
  });
