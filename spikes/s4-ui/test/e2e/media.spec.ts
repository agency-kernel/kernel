// media@1 (block B7) in the browser: cards and gallery from a list's rows; a link opens in a new tab only over https
// on a declared host, an image loads only from there or an `asset:` path, and a hostile URL in a row (javascript:,
// data:, protocol-relative, an @ look-alike, http, an IP literal, an asset path with ..) becomes plain text with no
// link and no image; nothing renders in a frame. The block is added to oakridge's
// learners page over a test query; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const HOSTS = ['media.example.org'];
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'a', last_name: 'Welcome video', first_name: 'Two minutes', email: 'https://media.example.org/v/1', notes: 'asset:gallery/one.png' },
  { id: 'b', last_name: 'Script link', email: 'javascript:alert(1)', notes: 'data:image/png;base64,AAAA' },
  { id: 'c', last_name: 'Protocol relative', email: '//evil.example/x', notes: 'https://evil.example/t.png' },
  { id: 'd', last_name: 'Userinfo trick', email: 'https://media.example.org@evil.example/x' },
  { id: 'e', last_name: 'Plain http', email: 'http://media.example.org/v/2' },
  { id: 'f', last_name: 'Loopback', email: 'https://127.0.0.1/v/3', notes: 'asset:../secret.png' },
];

async function setUp(page: Page, variant: 'cards' | 'gallery') {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries['q.media.list'] = { entity: 'learner', kind: 'list', fields: ['id', 'last_name', 'first_name', 'email', 'notes'] };
  files.cedar.roles.manager.queries.push('q.media.list');
  files.tenant.link_hosts = [...files.tenant.link_hosts, ...HOSTS];
  files.pages['page.learners'].layout.children.unshift({
    type: 'block',
    id: 'media',
    block: 'media@1',
    props: { query: 'q.media.list', title: 'Resources', variant, hosts: HOSTS, icon: 'video', fields: { url: 'email', title: 'last_name', description: 'first_name', thumbnail: 'notes' } },
  });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const outside: string[] = [];
  await page.route('**/*', (route) => {
    const u = new URL(route.request().url());
    if (u.hostname !== 'localhost') {
      outside.push(u.href);
      return route.fulfill({ status: 204 });
    }
    return route.fallback();
  });
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { outside };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

for (const variant of ['cards', 'gallery'] as const)
  test(`web ${variant}: only the declared https host and the pack asset open; hostile URLs are plain text`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const api = await setUp(page, variant);
    const errors = await open(page, WEB);
    const m = page.getByRole('region', { name: 'Resources' });
    await expect(m.getByRole('listitem')).toHaveCount(6);
    await expect(m.getByRole('link')).toHaveCount(1);
    const link = m.getByRole('link', { name: 'Welcome video' });
    await expect(link).toHaveAttribute('href', 'https://media.example.org/v/1');
    await expect(link).toHaveAttribute('target', '_blank');
    await expect(link).toHaveAttribute('rel', /noopener/);
    for (const t of ['Script link', 'Protocol relative', 'Userinfo trick', 'Plain http', 'Loopback']) await expect(m.getByText(t, { exact: true })).toBeVisible();
    // one image (the pack asset); no image from a refused URL
    await expect(m.locator('img')).toHaveCount(1);
    await expect(m.locator('img')).toHaveAttribute('src', 'assets/gallery/one.png');
    await expect(page.locator('iframe, embed, object')).toHaveCount(0);
    expect(await m.evaluate((el) => [...el.querySelectorAll('[href]')].map((a) => a.getAttribute('href')))).toEqual(['https://media.example.org/v/1']);
    expect(api.outside.filter((h) => !h.startsWith('https://media.example.org/'))).toEqual([]);
    expect(errors).toEqual([]);
  });

test('native: the same cards; only the allowed link is a link', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page, 'cards');
  const errors = await open(page, NATIVE);
  const m = page.getByRole('region', { name: 'Resources' });
  await expect(m.getByRole('listitem')).toHaveCount(6);
  await expect(m.getByRole('link')).toHaveCount(1);
  await expect(m.getByRole('link', { name: 'Welcome video' })).toHaveAttribute('href', 'https://media.example.org/v/1');
  await expect(m.getByText('Script link', { exact: true })).toBeVisible();
  expect(api.outside.filter((h) => !h.startsWith('https://media.example.org/'))).toEqual([]);
  expect(errors).toEqual([]);
});

/** How many cards the first row holds. */
const firstRow = (page: Page) =>
  page.getByRole('region', { name: 'Resources' }).getByRole('listitem').evaluateAll((all) => {
    const at = all.map((e) => e.getBoundingClientRect());
    return at.filter((r) => Math.abs(r.top - at[0].top) < 2).length;
  });
for (const variant of ['cards', 'gallery'] as const)
  test(`${variant}: the phone app lays the cards out in the web's columns, on a phone and on a wide screen`, async ({ browser }) => {
    for (const width of [375, 1000, 1400]) {
      const at: number[] = [];
      for (const base of [WEB, NATIVE]) {
        const page = await (await browser.newContext({ viewport: { width, height: 900 } })).newPage();
        await setUp(page, variant);
        await open(page, base);
        await expect(page.getByRole('region', { name: 'Resources' }).getByRole('listitem')).toHaveCount(6);
        await page.waitForTimeout(150); // onLayout
        at.push(await firstRow(page));
        // a gallery's caption is its title alone; a card has its description
        await expect(page.getByRole('region', { name: 'Resources' }).getByText('Two minutes', { exact: true })).toHaveCount(variant === 'gallery' ? 0 : 1);
        // the block's icon stands where there is no picture
        if (base === NATIVE) await expect(page.getByRole('region', { name: 'Resources' }).locator('svg'), 'THE ICON WHERE NO PICTURE IS').toHaveCount(5);
        if (base === NATIVE) await expect(page.getByTestId('media-ph'), 'THE PLACE OF THE PICTURE').toHaveCount(5);
        await page.context().close();
      }
      if (width === 1400) expect(at[0], 'a wide screen has columns').toBeGreaterThan(1);
      expect(at[1], `THE SAME COLUMNS at ${width}`).toBe(at[0]);
    }
  });
