// G-PCL-18: a filter bar over a chart (a page that validates as a pack writes it) narrows every count of the chart, the
// fixed ones kept. G-PCL-23: chips over a multi-select are drawn (the server serves `contains_any` there, never `in`)
// and send `contains_any`; chips over a plain field keep `in`. Web at a phone, a tablet and a desktop width, keyboard
// only for the chips; native draws the chips and counts them as set (no native list reads the filter yet). oakridge's
// learners page, the records API mocked, its meta serving the kernel's operator table (and a multi-select `modes`).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant, validateBundle } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB, horizontalOverflow as overflow } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const WIDTHS = [375, 768, 1440];
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const CHART = {
  type: 'block',
  id: 'by_group',
  block: 'chart@1',
  props: {
    query: 'q.learners.kpis',
    by: 'group_id',
    kind: 'stacked_bar',
    title: 'Learners per group',
    counts: [
      { label: 'Active', args: { 'f.status': '"active"' } },
      { label: 'Archived', args: { 'f.status': '"archived"' } },
    ],
  },
};
const BAR = { type: 'block', id: 'chart_bar', block: 'filter-bar@1', props: { targets: ['by_group'], title: 'Filter the chart', fields: [{ field: 'level', ops: ['in'] }] } };
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', fields: [{ field: 'modes', kind: 'chips' }, { field: 'level', kind: 'chips' }] } };
const MODES = { name: 'modes', type: 'json', nullable: true, required: false, label: 'Modes', rules: { multiple: true, options: ['in_person', 'remote'] }, ref: null, options: [{ value: 'in_person', label: 'In person' }, { value: 'remote', label: 'Remote' }] };

/** The learners page with `nodes` first; `validate` also runs the publish checks. Returns the filters of every learner
 *  list read and of every chart count read. */
async function setUp(page: Page, nodes: any[], validate: boolean) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(...structuredClone(nodes));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  if (validate) expect(validateBundle(bundle)).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const lists: (string | null)[] = [];
  const counts: URL[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      const ops: Record<string, string[]> = { ...(core.records?.[entity]?.operators ?? {}) };
      if (entity === 'learner') {
        m.fields.push(MODES);
        ops.modes = ['contains_any', 'is_empty', 'is_not_empty'];
      }
      return json(route, 200, { ...m, list: { ...m.list, filter: [...m.list.filter, ...(entity === 'learner' ? ['modes'] : [])], operators: ops } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') {
      if (u.searchParams.get('by') === 'group_id') counts.push(u);
      return json(route, 200, { total: 3, by: { [u.searchParams.get('by') ?? '']: { '00000000-0000-4000-8000-0000000c0001': 3 } } });
    }
    if (kind === 'records' && entity === 'learner' && !id) {
      lists.push(u.searchParams.get('filter'));
      return json(route, 200, { items: [], total: 0, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { counts, last: () => JSON.parse(lists[lists.length - 1] ?? 'null') };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

/** A filter bar: drawn from 768 px, below that folded behind its title (opened by keyboard here). */
async function barOf(page: Page, name: string, width: number) {
  if (width < 768) {
    await page.locator('summary', { hasText: name }).focus();
    await page.keyboard.press('Enter');
  }
  return page.getByRole('form', { name });
}

/** A filter panel: inline from 768 px, below that a button opening it as a bottom sheet that applies when it closes
 *  (G-RESP-3), opened by keyboard here. */
async function panelOf(page: Page, name: string, width: number) {
  if (width >= 768) return { panel: page.getByRole('region', { name }), apply: async () => {} };
  await page.getByRole('button', { name: new RegExp(name) }).focus();
  await page.keyboard.press('Enter');
  const panel = page.getByRole('dialog', { name });
  await expect(panel).toBeVisible();
  return { panel, apply: () => panel.getByRole('button', { name: 'Apply' }).click() };
}

for (const width of WIDTHS) {
  test(`web ${width}: G-PCL-18 A FILTER BAR OVER A CHART NARROWS EVERY COUNT, THE FIXED ONES KEPT`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page, [BAR, CHART], true);
    const errors = await open(page, WEB);
    await expect.poll(() => api.counts.length).toBeGreaterThanOrEqual(2);
    const bar = await barOf(page, 'Filter the chart', width);
    await expect(bar).toBeVisible();
    const n = api.counts.length;
    const level = bar.getByRole('group', { name: 'Level' });
    await level.getByLabel('Level: Filters').selectOption('in');
    await level.getByRole('checkbox', { name: 'high' }).check();
    await bar.getByRole('button', { name: 'Apply' }).click();
    await expect.poll(() => api.counts.length).toBeGreaterThanOrEqual(n + 2);
    const after = api.counts.slice(n);
    for (const u of after) expect(JSON.parse(u.searchParams.get('filter')!)).toEqual({ field: 'level', op: 'in', values: ['high'] });
    expect(after.map((u) => u.searchParams.get('f.status')).sort()).toEqual(['active', 'archived']);
    const o = await overflow(page);
    expect(o.scroll, `no sideways scroll at ${width}`).toBeLessThanOrEqual(o.client);
    expect(errors).toEqual([]);
  });

  test(`web ${width}: G-PCL-23 CHIPS OVER A MULTI-SELECT SEND CONTAINS_ANY, BY KEYBOARD`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page, [PANEL], false);
    const errors = await open(page, WEB);
    const { panel, apply } = await panelOf(page, 'Find learners', width);
    const modes = panel.getByRole('group', { name: 'Modes' });
    await expect(modes.getByRole('button')).toHaveText(['In person', 'Remote']);
    // keyboard only: focus the first chip, Tab to the next, Space presses it
    await modes.getByRole('button', { name: 'In person' }).focus();
    await page.keyboard.press('Tab');
    await expect(modes.getByRole('button', { name: 'Remote' })).toBeFocused();
    await page.keyboard.press('Space');
    await expect(modes.getByRole('button', { name: 'Remote' })).toHaveAttribute('aria-pressed', 'true');
    // chips over a plain field keep `in`, ANDed
    await panel.getByRole('group', { name: 'Level' }).getByRole('button', { name: 'high' }).click();
    await apply();
    await expect.poll(api.last).toEqual({ and: [{ field: 'modes', op: 'contains_any', values: ['remote'] }, { field: 'level', op: 'in', values: ['high'] }] });
    const o = await overflow(page);
    expect(o.scroll, `no sideways scroll at ${width}`).toBeLessThanOrEqual(o.client);
    expect(errors).toEqual([]);
  });
}

test('native 375: G-PCL-23 CHIPS OVER A MULTI-SELECT ARE DRAWN, PRESSED AND COUNTED', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await setUp(page, [PANEL], false);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const modes = panel.getByRole('group', { name: 'Modes' });
  await expect(modes.getByRole('button')).toHaveText(['In person', 'Remote']);
  await modes.getByRole('button', { name: 'Remote' }).click();
  await expect(modes.getByRole('button', { name: 'Remote' })).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  const o = await overflow(page);
  expect(o.scroll).toBeLessThanOrEqual(o.client);
  expect(errors).toEqual([]);
});
