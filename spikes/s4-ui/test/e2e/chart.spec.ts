// chart@1 in the browser (web): each count reads `/count?by=<field>` with its own args, the categories are ordered by
// total and cut to the top N, the names of reference categories come from one list read of those categories only,
// a category's name, counts and total show on hover and focus (the category axis is hidden), the legend sits top left
// on a wide screen and bottom centre on a phone, a filter control above the chart narrows every count, and a failed
// or empty read says so. The chart is added to oakridge's learners page; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const G = (n: number) => `00000000-0000-4000-8000-0000000c00${String(n).padStart(2, '0')}`;
const NAMES = Object.fromEntries(Array.from({ length: 14 }, (_, i) => [G(i + 1), `Group ${String.fromCharCode(65 + i)}`]));

/** Learners per group and status (12 groups have learners: the chart shows the top 10). */
const ACTIVE: Record<string, number> = { [G(1)]: 5, [G(2)]: 1, [G(3)]: 2, [G(4)]: 7, [G(5)]: 1, [G(6)]: 1, [G(7)]: 3, [G(8)]: 1, [G(9)]: 1, [G(10)]: 1, [G(11)]: 1, [G(12)]: 1 };
const ARCHIVED: Record<string, number> = { [G(2)]: 6, [G(3)]: 1, [G(13)]: 0 };
const SESSIONS: Record<string, number> = { [G(1)]: 2, [G(14)]: 4 };

const STATUS_CHART = {
  type: 'block',
  id: 'by_group',
  block: 'chart@1',
  props: {
    query: 'q.learners.kpis',
    by: 'group_id',
    kind: 'stacked_bar',
    title: 'Learners per group',
    categories: { query: 'q.cohorts.list', value: 'id', label: 'name' },
    counts: [
      { label: 'Active', args: { 'f.status': '"active"' }, tone: 'category.1' },
      { label: 'Archived', args: { 'f.status': '"archived"' }, tone: 'category.2' },
    ],
  },
};
const MIX_CHART = {
  type: 'block',
  id: 'mix',
  block: 'chart@1',
  props: {
    query: 'q.learners.kpis',
    by: 'group_id',
    kind: 'stacked_bar',
    title: 'Learners and sessions',
    top: 3,
    categories: { query: 'q.cohorts.list' },
    counts: [{ label: 'Learners', args: { 'f.status': '"active"' } }, { label: 'Sessions', query: 'q.kv.sessions_count', by: 'cohort_id' }],
  },
};
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['by_group'], title: 'Filter the chart', fields: [{ field: 'level', kind: 'chips' }] } };

type Reads = { counts: URL[]; names: URL[] };

async function setUp(page: Page, nodes: any[], answer: (u: URL) => { status: number; body: unknown } | null = () => null, alone = false): Promise<Reads> {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries['q.kv.sessions_count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
  files.cedar.roles.manager.queries.push('q.kv.sessions_count');
  const all = files.pages['page.learners'].layout.children;
  all.splice(0, alone ? all.length : 0, ...structuredClone(nodes));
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
  const reads: Reads = { counts: [], names: [] };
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
      const by = u.searchParams.get('by');
      if (by === 'group_id' || by === 'cohort_id') reads.counts.push(u);
      const own = answer(u);
      if (own) return json(route, own.status, own.body);
      const status = u.searchParams.get('f.status');
      const map = entity === 'occurrence' ? SESSIONS : status === 'active' ? ACTIVE : status === 'archived' ? ARCHIVED : {};
      return json(route, 200, { total: Object.values(map).reduce((a, b) => a + b, 0), by: { [by ?? '']: map } });
    }
    if (kind === 'records' && entity === 'cohort' && !id) {
      reads.names.push(u);
      const f = JSON.parse(u.searchParams.get('filter') ?? 'null');
      const ids: string[] = f?.op === 'in' ? f.values : Object.keys(NAMES);
      return json(route, 200, { items: ids.map((x) => ({ id: x, name: NAMES[x] })), total: ids.length, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return reads;
}

async function open(page: Page) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

const rows = (page: Page, chart: string) => page.locator(`[data-node="${chart}"] .chart-row`);

test('a stacked bar per group: top 10 by total, ties by name, totals at the end, names only in the tooltip', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const reads = await setUp(page, [STATUS_CHART]);
  const errors = await open(page);
  const chart = page.getByRole('region', { name: 'Learners per group' });
  await expect(rows(page, 'by_group')).toHaveCount(10);
  // totals 7 (B: 1+6), 7 (D), 5 (A), 3 (C: 2+1), 3 (G), then 1s by name: E, F, H, I, J (K and L cut)
  const order = ['B', 'D', 'A', 'C', 'G', 'E', 'F', 'H', 'I', 'J'].map((x) => G(x.charCodeAt(0) - 64));
  expect(await rows(page, 'by_group').evaluateAll((els) => els.map((e) => e.getAttribute('data-key')))).toEqual(order);
  await expect(chart.locator('.chart-total')).toHaveText(['7', '7', '5', '3', '3', '1', '1', '1', '1', '1']);
  // the category axis is hidden: no name on screen until hover or focus
  await expect(chart.getByText('Group B')).toHaveCount(0);
  await expect(chart.getByRole('listitem', { name: 'Group B, Active 1, Archived 6, Total 7' })).toBeVisible();
  await rows(page, 'by_group').nth(0).hover();
  const tip = chart.getByRole('tooltip');
  await expect(tip).toContainText('Group B');
  await expect(tip).toContainText('Active: 1');
  await expect(tip).toContainText('Archived: 6');
  await rows(page, 'by_group').nth(2).focus();
  await expect(chart.getByRole('tooltip')).toContainText('Group A');
  // the stack: one segment per non-zero count, in the counts' order, coloured by their tone tokens
  const segs = rows(page, 'by_group').nth(0).locator('.chart-seg');
  await expect(segs).toHaveCount(2);
  expect(await segs.evaluateAll((els) => els.map((e) => (e as HTMLElement).style.background))).toEqual(['var(--color-category-1)', 'var(--color-category-2)']);
  // the longest bar fills its track; a bar of 1 is a seventh of it
  const width = (i: number) => rows(page, 'by_group').nth(i).locator('.chart-stack').evaluate((e) => e.getBoundingClientRect().width);
  expect(Math.abs((await width(9)) * 7 - (await width(0)))).toBeLessThan(2);
  // two count reads (one per status), the names of the 10 shown groups in one read
  expect(reads.counts.map((u) => u.searchParams.get('f.status')).sort()).toEqual(['active', 'archived']);
  expect(reads.counts.every((u) => u.pathname.endsWith('/v1/records/learner/count'))).toBe(true);
  // (the page's own cohort list is read too, without that filter)
  const named = reads.names.map((u) => JSON.parse(u.searchParams.get('filter') ?? 'null')).filter((f) => f?.op === 'in');
  expect(named).toEqual([{ field: 'id', op: 'in', values: order }]);
  await expect(chart.getByRole('list', { name: 'Legend' }).getByRole('listitem')).toHaveText(['Active', 'Archived']);
  expect(errors).toEqual([]);
});

test('counts of different entities stack over the same categories, each grouped by its own field', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const reads = await setUp(page, [MIX_CHART]);
  await open(page);
  await expect(rows(page, 'mix')).toHaveCount(3);
  // A: 5 learners + 2 sessions = 7; D: 7 learners; N: 4 sessions only
  expect(await rows(page, 'mix').evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')))).toEqual([
    'Group A, Learners 5, Sessions 2, Total 7',
    'Group D, Learners 7, Sessions 0, Total 7',
    'Group N, Learners 0, Sessions 4, Total 4',
  ]);
  const session = reads.counts.find((u) => u.pathname.includes('/occurrence/'))!;
  expect(session.searchParams.get('by')).toBe('cohort_id');
  expect(session.searchParams.get('f.status')).toBeNull();
});

test('the legend: top left on a wide screen, bottom centre on a phone; the chart grows with its bars', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, [STATUS_CHART]);
  await open(page);
  const chart = page.locator('[data-node="by_group"]');
  await expect(rows(page, 'by_group')).toHaveCount(10);
  const box = async (sel: string) => (await chart.locator(sel).boundingBox())!;
  let legend = await box('.chart-legend');
  let bars = await box('.chart-bars');
  expect(legend.y + legend.height).toBeLessThanOrEqual(bars.y);
  const first = (await chart.locator('.chart-legend li').first().boundingBox())!;
  expect(first.x - bars.x).toBeLessThan(2);
  const tall = (await chart.boundingBox())!.height;
  await page.setViewportSize({ width: 360, height: 800 });
  await page.reload();
  await expect(rows(page, 'by_group')).toHaveCount(10);
  legend = await box('.chart-legend');
  bars = await box('.chart-bars');
  expect(legend.y).toBeGreaterThanOrEqual(bars.y + bars.height);
  const items = chart.locator('.chart-legend li');
  const l = (await items.first().boundingBox())!;
  const r = (await items.last().boundingBox())!;
  expect(Math.abs(l.x - legend.x - (legend.x + legend.width - (r.x + r.width)))).toBeLessThan(3);
  expect(tall).toBeGreaterThan(10 * 24);
});

test('a filter control above the chart narrows every count, the fixed ones kept', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const reads = await setUp(page, [PANEL, STATUS_CHART]);
  await open(page);
  await expect(rows(page, 'by_group')).toHaveCount(10);
  const n = reads.counts.length;
  await page.getByRole('region', { name: 'Filter the chart' }).getByRole('button', { name: 'high' }).click();
  await expect.poll(() => reads.counts.length).toBeGreaterThanOrEqual(n + 2);
  const after = reads.counts.slice(n);
  for (const u of after) {
    expect(JSON.parse(u.searchParams.get('filter')!)).toEqual({ field: 'level', op: 'in', values: ['high'] });
    expect(u.searchParams.get('by')).toBe('group_id');
  }
  expect(after.map((u) => u.searchParams.get('f.status')).sort()).toEqual(['active', 'archived']);
});

// G-PCL-33: one panel and one period over a chart whose series count two entities; the sessions series maps each
// field the controls send to its own (`fields`), so each series is sent the filter under its own field names.
const MAPPED_CHART = {
  ...MIX_CHART,
  props: {
    ...MIX_CHART.props,
    counts: [MIX_CHART.props.counts[0], { ...MIX_CHART.props.counts[1], fields: { mode: 'delivery_mode', created_at: 'starts_at' } }],
  },
};
const MODE_PANEL = { type: 'block', id: 'mode_panel', block: 'filter-panel@1', props: { targets: ['mix'], title: 'Filter by mode', fields: [{ field: 'mode', kind: 'chips' }] } };
const MIX_PERIOD = { type: 'block', id: 'mix_period', block: 'timeframe@1', props: { targets: ['mix'], field: 'created_at', spans: ['this_month', 'this_year', 'all'] } };
const terms = (u: URL): any[] => {
  const f = JSON.parse(u.searchParams.get('filter') ?? 'null');
  return f === null ? [] : Array.isArray(f.and) ? f.and : [f];
};

for (const width of [375, 768, 1440])
  test(`web ${width}: G-PCL-33 one control over two entities sends each series its own fields`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const reads = await setUp(page, [MODE_PANEL, MIX_PERIOD, MAPPED_CHART]);
    const errors = await open(page);
    await expect(rows(page, 'mix')).not.toHaveCount(0);
    let n = reads.counts.length;
    // a phone shows the panel as a button and a sheet: the keyboard opens it, Apply sends the choice
    const panel = page.getByRole('region', { name: 'Filter by mode' });
    const sheet = (await panel.locator('[data-sheet]').count()) + (await page.locator('[data-sheet]').count()) > 0;
    let area = panel;
    if (sheet) {
      await panel.getByRole('button', { name: /Filter by mode/ }).focus();
      await page.keyboard.press('Enter');
      area = page.getByRole('dialog', { name: 'Filter by mode' });
    }
    await area.getByRole('button', { name: /in.person/i }).click();
    if (sheet) await area.locator('.fp-sheet-foot .primary').click();
    await expect.poll(() => reads.counts.length).toBeGreaterThanOrEqual(n + 2);
    let after = reads.counts.slice(n);
    const learners = after.filter((u) => !u.pathname.includes('/occurrence/'));
    const sessions = after.filter((u) => u.pathname.includes('/occurrence/'));
    expect(learners.length, 'G-PCL-33: THE LEARNER SERIES IS READ AGAIN').toBeGreaterThan(0);
    expect(sessions.length, 'G-PCL-33: THE SESSION SERIES IS READ AGAIN').toBeGreaterThan(0);
    for (const u of learners) expect(terms(u), 'G-PCL-33: LEARNERS FILTERED ON THEIR OWN MODE').toContainEqual({ field: 'mode', op: 'in', values: ['in_person'] });
    for (const u of sessions) {
      expect(terms(u), 'G-PCL-33: SESSIONS FILTERED ON THEIR DELIVERY MODE').toContainEqual({ field: 'delivery_mode', op: 'in', values: ['in_person'] });
      expect(terms(u).map((t) => t.field), 'G-PCL-33: NO LEARNER FIELD SENT TO SESSIONS').not.toContain('mode');
      expect(u.searchParams.get('by')).toBe('cohort_id');
    }
    n = reads.counts.length;
    await page.getByRole('radiogroup', { name: 'Period' }).getByRole('radio', { name: 'This year' }).click();
    await expect.poll(() => reads.counts.length).toBeGreaterThanOrEqual(n + 2);
    after = reads.counts.slice(n);
    for (const u of after) {
      const own = u.pathname.includes('/occurrence/') ? 'starts_at' : 'created_at';
      const dates = terms(u).filter((t) => t.op === 'relative');
      expect(dates.map((t) => t.field), `G-PCL-33: EACH SERIES TAKES THE PERIOD ON ITS OWN DATE (${own})`).toEqual([own]);
      expect(terms(u).map((t) => t.field), 'the mode chosen first is kept').toContain(own === 'starts_at' ? 'delivery_mode' : 'mode');
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 'no sideways scroll').toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });

// G-PCL-34: the sessions series leaves the period out (`created_at: null`): it is sent the mode only, and its legend
// says it is not narrowed by every filter, to a screen reader too
const UNNARROWED_CHART = {
  ...MIX_CHART,
  props: { ...MIX_CHART.props, counts: [MIX_CHART.props.counts[0], { ...MIX_CHART.props.counts[1], fields: { mode: 'delivery_mode', created_at: null } }] },
};

for (const width of [375, 768, 1440])
  test(`web ${width}: G-PCL-34 a series that leaves the period out is sent no date, and its legend says so`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const reads = await setUp(page, [MIX_PERIOD, UNNARROWED_CHART]);
    const errors = await open(page);
    await expect(rows(page, 'mix')).not.toHaveCount(0);
    const legend = page.getByRole('list', { name: 'Legend' });
    await expect(legend.getByRole('listitem').nth(1), 'G-PCL-34: THE LEGEND SAYS A SERIES IS NOT NARROWED').toHaveText(/^Sessions \(not narrowed by every filter\)$/);
    await expect(legend.getByRole('listitem').nth(0)).not.toContainText('not narrowed');
    // and beside its number, where a row says its counts
    const row = rows(page, 'mix').first();
    await expect(row, 'G-PCL-34: A ROW SAYS A SERIES IS NOT NARROWED').toHaveAccessibleName(/, Sessions [0-9]+ \(not narrowed by every filter\), Total [0-9]+$/);
    await row.focus();
    await expect(page.getByRole('tooltip').getByText(/^Sessions/), 'G-PCL-34: A TOOLTIP SAYS A SERIES IS NOT NARROWED').toHaveText(/^Sessions: [0-9]+ \(not narrowed by every filter\)$/);
    await expect(page.getByRole('tooltip').getByText(/^Learners/)).not.toContainText('not narrowed');
    const n = reads.counts.length;
    await page.getByRole('radiogroup', { name: 'Period' }).getByRole('radio', { name: 'This year' }).click();
    await expect.poll(() => reads.counts.length).toBeGreaterThanOrEqual(n + 2);
    const after = reads.counts.slice(n);
    const sessions = after.filter((u) => u.pathname.includes('/occurrence/'));
    const learners = after.filter((u) => !u.pathname.includes('/occurrence/'));
    expect(sessions.length).toBeGreaterThan(0);
    for (const u of sessions) expect(terms(u).filter((t) => t.op === 'relative'), 'G-PCL-34: A SERIES LEAVING THE PERIOD OUT IS SENT NO DATE').toEqual([]);
    for (const u of learners) expect(terms(u).map((t) => t.field), 'G-PCL-34: THE OTHER SERIES KEEPS THE PERIOD').toContain('created_at');
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 'no sideways scroll').toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });

// review: every kind of chart, with and without toggles, says it beside the series; a one-series donut, whose legend
// names categories, says it under the legend
for (const kind of ['bar', 'stacked_bar', 'line', 'donut'] as const)
  for (const toggles of [false, true])
    test(`web 1440: G-PCL-34 a ${kind} chart${toggles ? ' with toggles' : ''} says a series is not narrowed`, async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 900 });
      await setUp(page, [MIX_PERIOD, { ...UNNARROWED_CHART, props: { ...UNNARROWED_CHART.props, kind, toggles } }]);
      const errors = await open(page);
      const chart = page.locator('[data-node="mix"]');
      await expect(chart.getByRole('list', { name: 'Legend' }).getByRole('listitem').nth(1), `G-PCL-34: A ${kind.toUpperCase()} CHART SAYS IT`).toHaveText(/^Sessions( [0-9]+)? \(not narrowed by every filter\)$/);
      expect(errors).toEqual([]);
    });

test('web 1440: G-PCL-34 a one-series donut that leaves the period out says so under its legend', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const one = { ...UNNARROWED_CHART, props: { ...UNNARROWED_CHART.props, kind: 'donut', counts: [UNNARROWED_CHART.props.counts[1]] } };
  await setUp(page, [MIX_PERIOD, one]);
  const errors = await open(page);
  await expect(page.locator('[data-node="mix"]'), 'G-PCL-34: A ONE-SERIES DONUT SAYS IT').toContainText('(not narrowed by every filter)');
  expect(errors).toEqual([]);
});

test('a refused count makes the chart an error; nothing counted says so', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, [STATUS_CHART, MIX_CHART], (u) =>
    u.searchParams.get('f.status') === 'archived' ? { status: 403, body: { code: 'access.denied' } } : u.pathname.includes('/occurrence/') ? null : u.searchParams.get('f.status') === 'active' ? { status: 200, body: { total: 0, by: { group_id: {} } } } : null,
  );
  await open(page);
  await expect(page.getByRole('region', { name: 'Learners per group' }).getByRole('alert')).toHaveText('This chart could not be loaded.');
  await expect(page.locator('[data-node="by_group"] .chart-row')).toHaveCount(0);
  // the mix chart: no learners, but sessions; then a chart with nothing at all
  await expect(rows(page, 'mix')).toHaveCount(2);
});

test('nothing to count: the empty text, no bars and no legend', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, [STATUS_CHART], () => ({ status: 200, body: { total: 0, by: { group_id: {} } } }));
  await open(page);
  const chart = page.getByRole('region', { name: 'Learners per group' });
  await expect(chart.getByRole('status')).toHaveText('Nothing to show yet.');
  await expect(chart.locator('.chart-legend')).toHaveCount(0);
});

test('a donut and a line draw from the same counts', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const donut = { ...STATUS_CHART, id: 'donut', props: { ...STATUS_CHART.props, kind: 'donut', title: 'Donut' } };
  const line = { ...STATUS_CHART, id: 'line', props: { ...STATUS_CHART.props, kind: 'line', title: 'Line', top: 4 } };
  await setUp(page, [donut, line]);
  await open(page);
  // two counts: one slice each, their totals over the shown groups (active 23 of the top 10, archived 7)
  const d = page.getByRole('region', { name: 'Donut' });
  await expect(d.locator('circle[data-slice]')).toHaveCount(2);
  await expect(d.getByRole('img')).toHaveAttribute('aria-label', 'Active 23, Archived 7');
  await expect(d.getByRole('list', { name: 'Legend' }).getByRole('listitem')).toHaveText(['Active 23', 'Archived 7']);
  const l = page.getByRole('region', { name: 'Line' });
  await expect(l.locator('polyline')).toHaveCount(2);
  await expect(l.locator('.chart-row')).toHaveCount(4);
  await l.locator('.chart-row').first().hover();
  await expect(l.getByRole('tooltip')).toContainText('Group B');
});

// G-PCL-35: at the foot of a page the tooltip made the page higher, the row moved from under the pointer, the tooltip
// went, the page shrank, and so on, about once a second.
for (const [what, more, height] of [['bars', {}, 360], ['columns', { orientation: 'vertical' }, 360], ['a line', { kind: 'line' }, 360]] as const)
  test(`the last tooltip of ${what} at the foot of a page neither grows the page nor leaves the window`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height });
    await setUp(page, [{ ...STATUS_CHART, props: { ...STATUS_CHART.props, ...more } }], undefined, true);
    await open(page);
    const size = () => page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.scrollHeight, scrollY]);
    await expect(rows(page, 'by_group')).toHaveCount(10);
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    const was = await size();
    for (const i of [9, 0]) {
      const row = rows(page, 'by_group').nth(i);
      const b = (await row.boundingBox())!;
      const [top, end] = [Math.max(b.y, 0), Math.min(b.y + b.height, height)];
      await page.mouse.move(b.x + b.width / 2, (top + end) / 2);
      const tip = page.getByRole('tooltip');
      await expect(tip).toHaveCount(1);
      expect(await size(), `THE TOOLTIP DOES NOT GROW THE PAGE: ${what}`).toEqual(was);
      const t = (await tip.boundingBox())!;
      expect([t.x >= 0, t.y >= 0, t.x + t.width <= 1000, t.y + t.height <= height], `THE TOOLTIP STAYS IN THE WINDOW: ${what}, row ${i}`).toEqual([true, true, true, true]);
    }
  });

test('a tooltip stands beside its row, and goes with it when the page scrolls', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 600 });
  await setUp(page, [STATUS_CHART]);
  await open(page);
  const row = rows(page, 'by_group').first();
  await row.focus();
  const gap = async () => Math.round((await page.getByRole('tooltip').boundingBox())!.y - (await row.boundingBox())!.y - (await row.boundingBox())!.height);
  const was = await gap();
  expect(was, 'right under it').toBeGreaterThanOrEqual(0);
  expect(was).toBeLessThan(12);
  await page.evaluate(() => scrollBy(0, 40));
  await expect.poll(gap, { message: 'THE TOOLTIP GOES WITH ITS ROW' }).toBe(was);
});

// G-PCA2-4: a subtitle counting the categories shown, a series at an opacity, the legend's series as toggles (a series
// off is neither drawn nor counted, with no new read), and the chart's own empty and error texts.
const TOGGLED = {
  ...STATUS_CHART,
  props: {
    ...STATUS_CHART.props,
    subtitle: { one: '{count} group · by total', other: '{count} groups · by total' },
    toggles: true,
    counts: [STATUS_CHART.props.counts[0], { ...STATUS_CHART.props.counts[1], opacity: 0.3 }],
  },
};

test('G-PCA2-4: subtitle, a series at an opacity, and series toggles that redraw without reading again', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const reads = await setUp(page, [TOGGLED]);
  const errors = await open(page);
  const chart = page.getByRole('region', { name: 'Learners per group' });
  await expect(rows(page, 'by_group')).toHaveCount(10);
  await expect(chart.locator('.chart-subtitle'), 'G-PCA2-4: the subtitle counts the groups shown').toHaveText('10 groups · by total');
  const segs = rows(page, 'by_group').nth(0).locator('.chart-seg');
  expect(await segs.evaluateAll((els) => els.map((e) => (e as HTMLElement).style.background))).toEqual(['var(--color-category-1)', 'color-mix(in srgb, var(--color-category-2) 30%, transparent)']);
  const archived = chart.getByRole('button', { name: 'Archived' });
  await expect(archived).toHaveAttribute('aria-pressed', 'true');
  const before = reads.counts.length;
  await archived.click();
  await expect(archived, 'G-PCA2-4: a toggle switched off').toHaveAttribute('aria-pressed', 'false');
  // Archived off: B falls from 7 to 1, D (7) leads; no segment of the archived series is left
  await expect(rows(page, 'by_group').first()).toHaveAttribute('data-key', G(4));
  await expect(chart.locator('.chart-seg[data-count="1"]')).toHaveCount(0);
  await expect(chart.locator('.chart-total').first()).toHaveText('7');
  expect(reads.counts.length, 'G-PCA2-4: toggles read nothing again').toBe(before);
  await archived.click();
  await expect(rows(page, 'by_group').first()).toHaveAttribute('data-key', G(2));
  expect(errors).toEqual([]);
});

test("G-PCA2-4: the chart's own empty and error texts", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const own = (props: object) => ({ ...STATUS_CHART, props: { ...STATUS_CHART.props, ...props } });
  await setUp(page, [own({ empty: { title: 'No learners for these filters', hint: 'Change the period' }, subtitle: '{count} groups' })], () => ({ status: 200, body: { total: 0, by: { group_id: {} } } }));
  await open(page);
  const chart = page.getByRole('region', { name: 'Learners per group' });
  await expect(chart.getByRole('status')).toHaveText('No learners for these filtersChange the period');
  await expect(chart.locator('.chart-subtitle'), 'G-PCA2-4: no subtitle when empty').toHaveCount(0);
});

test("G-PCA2-4: the chart's own error text", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, [{ ...STATUS_CHART, props: { ...STATUS_CHART.props, error: 'The data could not be loaded.' } }], () => ({ status: 403, body: { code: 'access.denied' } }));
  await open(page);
  await expect(page.getByRole('region', { name: 'Learners per group' }).getByRole('alert')).toHaveText('The data could not be loaded.');
});
