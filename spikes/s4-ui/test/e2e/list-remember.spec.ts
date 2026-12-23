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

function withRemember(files: any, on = true) {
  if (!on) return files;
  const walk = (n: any): void => {
    if (!n || typeof n !== 'object') return;
    if (n.id === 'list' && n.block === 'table@2') n.props.remember = 'session';
    for (const v of Object.values(n)) if (typeof v === 'object') walk(v);
  };
  walk(files.pages['page.learners']);
  return files;
}

async function setUp(page: Page, roles = 'manager', remember = true) {
  const files: any = withRemember(structuredClone(loadTenant(TENANT)), remember);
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
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [{ id: 'v-all', name: 'Everyone', definition: {} }] });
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
