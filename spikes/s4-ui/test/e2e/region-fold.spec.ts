// G27: a foldable region in the browser (web). A region with `collapsible: { label, collapsed: true }` shows only its
// disclosure button; its blocks are not drawn and do not read until the user opens it, by keyboard (Enter, Space) as
// by pointer; opened, it folds again. A region shown at first draws its blocks and reads with the page. A chart is put
// in a region on oakridge's learners page; the records API is mocked and its count reads are counted.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CHART = {
  type: 'block',
  id: 'by_level',
  block: 'chart@1',
  props: { query: 'q.learners.kpis', by: 'level', kind: 'stacked_bar', title: 'Learners per level', counts: [{ label: 'Active', args: { 'f.status': '"active"' } }] },
};
const region = (collapsed: boolean, children: unknown[] = [CHART]) => ({ type: 'region', id: 'secondary', label: 'Secondary figures', collapsible: { label: 'See more figures', collapsed }, children });

async function setUp(page: Page, collapsed: boolean, children?: unknown[]): Promise<URL[]> {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(region(collapsed, children));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const counts: URL[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') {
      if (u.searchParams.get('by') === 'level') counts.push(u);
      return json(route, 200, { total: 5, by: { [u.searchParams.get('by') ?? '']: { beginner: 3, advanced: 2 } } });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return counts;
}

async function open(page: Page, base: string = WEB) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

test('a folded region reads nothing until opened by keyboard, and folds again', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const counts = await setUp(page, true);
  const errors = await open(page);
  const toggle = page.getByRole('region', { name: 'Secondary figures' }).getByRole('button', { name: 'See more figures' });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  // the rest of the page has loaded: the folded chart is neither drawn nor read
  await page.waitForLoadState('networkidle');
  await expect(page.locator('[data-node="by_level"]')).toHaveCount(0);
  expect(counts, 'a folded region runs no query').toHaveLength(0);
  // Enter opens it: the chart is drawn and reads its count
  await toggle.focus();
  await page.keyboard.press('Enter');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(page.getByRole('region', { name: 'Learners per level' })).toBeVisible();
  await expect.poll(() => counts.length).toBeGreaterThan(0);
  // Space folds it: the chart is gone, focus stays on the button
  await page.keyboard.press(' ');
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('[data-node="by_level"]')).toHaveCount(0);
  await expect(toggle).toBeFocused();
  // and Enter opens it again
  await page.keyboard.press('Enter');
  await expect(page.getByRole('region', { name: 'Learners per level' })).toBeVisible();
  expect(errors).toEqual([]);
});

test('a region shown at first draws and reads its blocks with the page', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const counts = await setUp(page, false);
  const errors = await open(page);
  const toggle = page.getByRole('region', { name: 'Secondary figures' }).getByRole('button', { name: 'See more figures' });
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(page.getByRole('region', { name: 'Learners per level' })).toBeVisible();
  await expect.poll(() => counts.length).toBeGreaterThan(0);
  await toggle.click();
  await expect(page.locator('[data-node="by_level"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

// The native renderer (react-native-web build), same page. chart@1 has no native block yet, so the region holds a
// chooser@1 (a native block): folded, the region draws only its button; the children are not drawn, so a block
// there would not read (the web test above counts the reads). Pressing draws them.
const CHOOSER = { type: 'block', id: 'create', block: 'chooser@1', props: { title: 'What to create', columns: 1, options: [{ id: 'learner', label: 'A learner', command: 'learner.create' }] } };

test('native: a folded region draws only its button until pressed', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, true, [CHOOSER]);
  const errors = await open(page, NATIVE);
  const toggle = page.getByRole('region', { name: 'Secondary figures' }).getByRole('button', { name: 'See more figures' });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await page.waitForLoadState('networkidle');
  await expect(page.getByRole('region', { name: 'What to create' })).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(page.getByRole('region', { name: 'What to create' })).toBeVisible();
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(page.getByRole('region', { name: 'What to create' })).toHaveCount(0);
  expect(errors).toEqual([]);
});
