// f-stats-period: one period over a dashboard. A timeframe@1 on oakridge's learners page targets a learners count tile
// (on `created_at`, compared with the period before) and a sessions count tile (another entity, on `starts_at`). The
// choice is in the address, so a reload keeps it; the comparing tile shows the change, none when the period before
// counted nothing, none for all time. The records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PERIOD = { type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['kpi_active', 'kpi_sessions'], field: 'created_at', fields: { kpi_sessions: 'starts_at' }, spans: ['this_month', 'this_year', { span: 'last_days', n: 30 }, 'all'] } };

/** A count the test holds back until it says so (rev8 #528: a slow answer for the period before). */
type Hold = { when: (f: any) => boolean; release: () => void; done: Promise<void> };
const hold = (when: (f: any) => boolean): Hold => {
  let release = () => {};
  const done = new Promise<void>((r) => (release = r));
  return { when, release: () => release(), done };
};

async function setUp(page: Page, opts: { list?: boolean; shared?: boolean; hold?: Hold; yearBefore?: number } = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries['q.sessions.count'] = { entity: 'occurrence', kind: 'count', fields: ['count'] };
  files.cedar.roles.manager.queries.push('q.sessions.count');
  const layout = files.pages['page.learners'].layout;
  layout.children = layout.children.filter((n: any) => n.id === 'kpis' || (opts.list && n.id === 'list'));
  const kpis = layout.children[0];
  kpis.children = kpis.children.filter((n: any) => n.id === 'kpi_active');
  Object.assign(kpis.children[0].props, { query: 'q.learners.kpis', value: 'count', compare: 'previous' });
  delete kpis.children[0].props.source;
  kpis.children.push({ type: 'block', id: 'kpi_sessions', block: 'tile@1', props: { query: 'q.sessions.count', label: 'Sessions', value: 'count' } });
  const period = structuredClone(PERIOD);
  if (opts.list) period.props.targets.push('list');
  if (opts.shared) {
    // two tiles read one count of the page's data, which the period targets by its name
    (files.pages['page.learners'].data ??= {}).held = { query: 'q.sessions.count' };
    Object.assign(period.props, { targets: ['kpi_active', 'held'], fields: { held: 'starts_at' }, spans: ['this_term', 'this_school_year', 'all'] });
    const tile = kpis.children.pop();
    for (const id of ['held_a', 'held_b']) kpis.children.push({ ...tile, id, props: { source: 'held', label: id, value: 'count' } });
  }
  layout.children.unshift(period);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const counts: { entity: string; filter: any }[] = [];
  const lists: (string | null)[] = [];
  // learners: this month 15 (the month before 12), this year 40 (the year before 0), the last 30 days 9, all 60
  const learners = (f: any) => (!f ? 60 : f.span === 'this_month' ? (f.back ? 12 : 15) : f.span === 'this_year' ? (f.back ? (opts.yearBefore ?? 0) : 40) : 9);
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {} } });
    }
    if (kind === 'records' && id === 'count') {
      const f = u.searchParams.get('filter');
      const filter = f ? JSON.parse(f) : null;
      counts.push({ entity, filter });
      if (opts.hold?.when(filter)) await opts.hold.done;
      return json(route, 200, { total: entity === 'occurrence' ? (filter ? 7 : 70) : learners(filter) });
    }
    if (kind === 'records' && !id) {
      lists.push(u.searchParams.get('filter'));
      return json(route, 200, { items: [], total: 0, can: {} });
    }
    return json(route, 404, { code: 'record.not_found' });
  });
  return { counts, lists };
}

test('web: one period over tiles of two entities, kept in the address; the comparing tile shows the change', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const active = page.locator('[data-node="kpi_active"]');
  const sessions = page.locator('[data-node="kpi_sessions"]');
  const period = page.getByRole('radiogroup', { name: 'Period' });
  // the first choice until the reader picks one: this month, against the month before
  await expect(active).toHaveAttribute('data-value', '15');
  await expect(active.locator('.tile-trend'), 'PERIOD E2E: THE CHANGE ON THE MONTH BEFORE').toHaveText('▲ 25% on the period before');
  await expect(sessions).toHaveAttribute('data-value', '7');
  expect(api.counts).toContainEqual({ entity: 'occurrence', filter: { field: 'starts_at', op: 'relative', span: 'this_month' } });
  expect(api.counts).toContainEqual({ entity: 'learner', filter: { field: 'created_at', op: 'relative', span: 'this_month', back: 1 } });
  expect(api.counts.filter((c) => !c.filter), 'no target read once without the period').toEqual([]);
  // this year: the year before counted nothing, so no trend
  await period.getByRole('radio', { name: 'This year' }).click();
  await expect(active).toHaveAttribute('data-value', '40');
  await expect(active.locator('.tile-trend'), 'PERIOD E2E: NO TREND WHEN BEFORE IS 0').toHaveCount(0);
  expect(page.url()).toContain('period=this_year');
  await page.reload();
  await expect(period.getByRole('radio', { name: 'This year' }), 'a reload keeps the period').toHaveAttribute('aria-checked', 'true');
  await expect(active).toHaveAttribute('data-value', '40');
  // a counted span has no calendar period before it; all time narrows nothing
  await period.getByRole('radio', { name: 'Last 30 days' }).click();
  await expect(active).toHaveAttribute('data-value', '9');
  await expect(active.locator('.tile-trend')).toHaveCount(0);
  await period.getByRole('radio', { name: 'All time' }).click();
  await expect(active).toHaveAttribute('data-value', '60');
  await expect(sessions).toHaveAttribute('data-value', '70');
  await expect(active.locator('.tile-trend')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('native: the same period and change', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await setUp(page);
  await signIn(page, 't');
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const active = page.getByTestId('node-kpi_active');
  await expect(active).toContainText('15');
  await expect(active, 'PERIOD E2E NATIVE: THE CHANGE').toContainText('▲ 25% on the period before');
  await page.getByRole('radio', { name: 'This year' }).click();
  await expect(active).toContainText('40');
  await expect(active).not.toContainText('period before');
  await expect(page.getByTestId('node-kpi_sessions')).toContainText('7');
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name}: two tiles on one count of the page follow the period, read once`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const api = await setUp(page, { shared: true });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    const tile = (id: string) => (name === 'web' ? page.locator(`[data-node="${id}"]`) : page.getByTestId(`node-${id}`));
    const asked = () => api.counts.filter((c) => c.entity === 'occurrence').map((c) => c.filter?.span ?? 'all');
    for (const id of ['held_a', 'held_b']) await expect(tile(id)).toContainText('7');
    expect(new Set(asked()), 'SHARED E2E: THE TERM IS ASKED').toEqual(new Set(['this_term']));
    api.counts.length = 0;
    await page.getByRole('radio', { name: 'This school year' }).click();
    await expect.poll(asked, 'SHARED E2E: ONE READ FOR BOTH TILES').toEqual(['this_school_year']);
    await page.getByRole('radio', { name: 'All time' }).click();
    for (const id of ['held_a', 'held_b']) await expect(tile(id)).toContainText('70');
  });
  // rev8 #528 MUST 1: while the period before is still being read, its old count is of another period
  test(`${name}: the change waits for the count of the period before`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const held = hold((f) => f?.span === 'this_year' && f.back === 1);
    await setUp(page, { hold: held, yearBefore: 20 });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    const active = name === 'web' ? page.locator('[data-node="kpi_active"]') : page.getByTestId('node-kpi_active');
    await expect(active).toContainText('▲ 25% on the period before');
    await page.getByRole('radio', { name: 'This year' }).click();
    await expect(active).toContainText('40');
    // the year before is held: 40 against the month before's 12 would be a change of two periods
    await page.waitForTimeout(500);
    await expect(active, 'PERIOD E2E: A CHANGE OF TWO PERIODS').not.toContainText('period before');
    held.release();
    await expect(active, 'the change once both counts are in').toContainText('▲ 100% on the period before');
  });

  // rev8 #528 MUST 2: a records list under the period reads only the rows of that period, web and native
  test(`${name}: a records list under the period reads its rows`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const api = await setUp(page, { list: true });
    await signIn(page, 't');
    await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
    const has = (span: string) => () => api.lists.some((f) => !!f && f.includes('"created_at"') && f.includes('"relative"') && f.includes(`"${span}"`));
    await expect.poll(has('this_month'), { message: 'PERIOD E2E: A LIST IGNORES THE PERIOD' }).toBe(true);
    expect(api.lists.filter((f) => !f || !f.includes('"relative"')), 'no list read without the period').toEqual([]);
    await page.getByRole('radio', { name: 'This year' }).click();
    await expect.poll(has('this_year')).toBe(true);
  });
}
