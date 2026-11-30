// chooser@1 (block B6) in the browser, web and native harness: the options the reader may use, each with its icon,
// label and description; a route option is a link that opens its page, a command option a button that runs it; an
// unknown icon draws nothing and an unknown tone is plain, without an error. The chooser is added to oakridge's
// learners page in the compiled bundle; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CHOOSER = {
  type: 'block',
  id: 'create',
  block: 'chooser@1',
  props: {
    title: 'What to create',
    intro: 'Pick one.',
    columns: 2,
    options: [
      { id: 'learner', label: 'A learner', description: 'One person, added now', icon: 'user', tone: 'brand', command: 'learner.create' },
      { id: 'group', label: 'A group', description: 'Opens the groups page', icon: 'users', route: 'page.cohorts', args: { new: '1' } },
      { id: 'series', label: 'A change to a series', icon: 'calendar', call: 'occurrences.edit', route: 'page.sessions' },
    ],
  },
};

async function setUp(page: Page, roles: string[], doc: (d: any) => void = () => {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(CHOOSER));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    const d = compileScreen(bundle, { roles, size: size as any, client, locale: 'en', route: routeId }).doc;
    doc(d);
    return json(route, 200, d);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (route.request().method() === 'POST') {
      posts.push(u.pathname);
      return json(route, 201, { id: '00000000-0000-4000-8000-000000000001', version: 1 });
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { posts };
}

async function open(page: Page, base: string, roles: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=${roles}&client=web-1&locale=en#/page.learners`);
  return errors;
}

test('web: the reader sees the options they may use; a route opens its page, a command runs', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page, ['manager']);
  const errors = await open(page, WEB, 'manager');
  const c = page.getByRole('region', { name: 'What to create' });
  await expect(c.getByRole('listitem')).toHaveCount(2); // the series call is not the manager's
  await expect(c.getByRole('link', { name: /A group/ })).toHaveAttribute('href', '#/page.cohorts?new=1');
  await expect(c.locator('[data-option="learner"] svg[data-icon="user"]')).toHaveCount(1);
  await expect(c.getByText('One person, added now')).toBeVisible();
  // two columns side by side on a wide screen
  const [a, b] = await c.locator('.chooser-option').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().top));
  expect(a).toBe(b);
  await c.getByRole('button', { name: /A learner/ }).click();
  await expect.poll(() => api.posts).toContain('/v1/records/learner');
  await c.getByRole('link', { name: /A group/ }).click();
  await expect(page).toHaveURL(/#\/page\.cohorts\?new=1$/);
  expect(errors).toEqual([]);
});

test('web: one column on a phone; an unknown icon draws nothing, an unknown tone is plain', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await setUp(page, ['manager'], (d) => {
    const visit = (n: any) => {
      if (n?.id === 'create') (n.props.options[0].icon = 'teleporter'), (n.props.options[0].tone = 'ultraviolet'), n.props.options.push({ id: 'bad', label: 'No target' });
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(d.root);
  });
  const errors = await open(page, WEB, 'manager');
  const c = page.getByRole('region', { name: 'What to create' });
  await expect(c.getByRole('listitem')).toHaveCount(2);
  await expect(c.locator('[data-option="learner"] svg')).toHaveCount(0);
  const [a, b] = await c.locator('.chooser-option').evaluateAll((els) => els.map((e) => e.getBoundingClientRect().left));
  expect(a).toBe(b);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(errors).toEqual([]);
});

test('native: the same options; a route option is a link, a command option a button', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page, ['manager']);
  const errors = await open(page, NATIVE, 'manager');
  const c = page.getByRole('region', { name: 'What to create' });
  await expect(c.getByRole('listitem')).toHaveCount(2);
  await expect(c.getByRole('link', { name: /A group/ })).toHaveAttribute('href', '#/page.cohorts?new=1');
  await c.getByRole('button', { name: /A learner/ }).click();
  await expect.poll(() => api.posts).toContain('/v1/records/learner');
  expect(errors).toEqual([]);
});
