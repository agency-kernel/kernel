// filter-panel@1's `values` widget in the browser, web and native harness: nothing is read before it opens; opened, it
// lists the values the page's own list holds, narrowed by the panel's other fields, searches them, and filters by
// those chosen. The panel is added to oakridge's learners page in the compiled bundle; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const TUESDAY = '00000000-0000-4000-8000-0000000c0001';
const THURSDAY = '00000000-0000-4000-8000-0000000c0002';
const PANEL = { type: 'block', id: 'panel', block: 'filter-panel@1', props: { targets: ['list'], title: 'Find learners', fields: [{ field: 'level', kind: 'chips' }, { field: 'group_id', kind: 'values' }] } };

// the list under a tab strip and a period, and a header that reads it again
const TABS = { target: 'list', items: [{ id: 'active', label: 'Active', where: { field: 'status', op: 'eq', value: 'active' } }, { id: 'all', label: 'All' }] };
const PERIOD = { type: 'block', id: 'period', block: 'timeframe@1', props: { targets: ['list'], field: 'created_at', spans: ['this_month', 'all'] } };
const HEAD = { type: 'block', id: 'head', block: 'widget-card@1', props: { variant: 'section', title: 'Learners' }, actions: [{ refresh: ['list'], label: 'Read the learners again', icon: 'refresh' }] };
function underTabs(nodes: any[]) {
  const i = nodes.findIndex((n) => n.id === 'list');
  nodes.splice(i, 1, { type: 'tabs', id: 'groups', presets: structuredClone(TABS), tabs: [{ id: 'one', label: 'Learners', children: [nodes[i]] }] });
  nodes.unshift(structuredClone(HEAD), structuredClone(PERIOD));
}

/** `slow`: a search for it is answered late. */
async function open(page: Page, base: string, more?: (nodes: any[]) => void, slow?: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(PANEL));
  more?.(files.pages['page.learners'].layout.children);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const values: URLSearchParams[] = [];
  const late = { done: false };
  const lists: (string | null)[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      return json(route, 200, { ...m, list: { ...m.list, operators: core.records?.[entity]?.operators ?? {}, spans: ['today', 'this_month'] } });
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'values') {
      values.push(u.searchParams);
      const find = u.searchParams.get('find');
      if (find && find.length < 2) return json(route, 422, { code: 'filter.find_too_short', params: { field: 'group_id', min: 2 } });
      if (find && find === slow) {
        await new Promise((r) => setTimeout(r, 1500));
        late.done = true;
        return json(route, 200, { values: [{ value: TUESDAY, label: 'Late group', count: 9 }], more: false }).catch(() => undefined);
      }
      if (u.searchParams.get('offset')) return json(route, 200, { values: [{ value: THURSDAY, label: 'Thursday group', count: 2 }], more: false });
      if (find) return json(route, 200, { values: [{ value: THURSDAY, label: 'Thursday group', count: 2 }], more: false });
      return json(route, 200, { values: [{ value: TUESDAY, label: 'Tuesday group', count: 5 }], more: true });
    }
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) lists.push(u.searchParams.get('filter'));
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  const seen: string[] = [];
  page.on('pageerror', (e) => seen.push(e.message));
  await page.setViewportSize({ width: 1400, height: 900 });
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return { seen, values, late, last: () => JSON.parse(lists[lists.length - 1] ?? 'null') };
}

test('web VALUES: read on opening, narrowed by the other fields, searched, and chosen', async ({ page }) => {
  const { seen, values, last } = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('button', { name: 'high' }).click();
  await expect.poll(last).toEqual({ field: 'level', op: 'in', values: ['high'] });
  expect(values, 'NOTHING IS READ BEFORE IT OPENS').toHaveLength(0);
  const box = panel.locator('[data-kind="values"]');
  await box.locator('summary').click();
  await expect(box.getByRole('checkbox', { name: /Tuesday group/ })).toBeVisible();
  expect(JSON.parse(values[0].get('filter')!)).toEqual({ field: 'level', op: 'in', values: ['high'] });
  await box.getByRole('button', { name: 'Show more' }).click();
  await expect(box.getByRole('checkbox')).toHaveCount(2);
  await box.getByRole('checkbox', { name: /Tuesday group/ }).check();
  await expect.poll(last).toEqual({ and: [{ field: 'level', op: 'in', values: ['high'] }, { field: 'group_id', op: 'in', values: [TUESDAY] }] });
  await expect(box.getByText('1 chosen')).toBeVisible();
  expect(values.every((v) => !v.get('filter')!.includes('group_id')), 'its own choice does not narrow it').toBe(true);
  // a search that leaves the chosen one out keeps it in sight, under its name
  await box.getByRole('searchbox').fill('t');
  await expect(box.getByRole('status')).toHaveText('Type at least 2 letters');
  await box.getByRole('searchbox').fill('thu');
  await expect(box.getByRole('checkbox')).toHaveCount(2);
  await expect(box.getByRole('checkbox', { name: 'Tuesday group' })).toBeChecked();
  await box.getByRole('checkbox', { name: 'Tuesday group' }).uncheck();
  await expect.poll(last).toEqual({ field: 'level', op: 'in', values: ['high'] });
  expect(seen).toEqual([]);
});

test('native VALUES: the same choices as buttons', async ({ page }) => {
  const { seen, values } = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const toggle = panel.getByRole('button', { name: 'Group', exact: true });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  expect(values).toHaveLength(0);
  await toggle.click();
  const tuesday = panel.getByRole('button', { name: 'Tuesday group (5)' });
  await tuesday.click();
  await expect(tuesday).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  await panel.getByLabel('Group: Search').fill('thu');
  await expect(panel.getByRole('button', { name: 'Thursday group (2)' })).toBeVisible();
  await expect(panel.getByRole('button', { name: 'Tuesday group', exact: true })).toHaveAttribute('aria-pressed', 'true');
  expect(seen).toEqual([]);
});

// review #687: the choices are those of the list as it stands, and stay so
const term = (field: string, x: object) => ({ field, ...x });
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`${name} VALUES: of the list as its tab, its period and a refresh leave it`, async ({ page }) => {
    const { seen, values, last } = await open(page, base, underTabs);
    const panel = page.getByRole('region', { name: 'Find learners' });
    if (name === 'web') await panel.locator('[data-kind="values"] summary').click();
    else await panel.getByRole('button', { name: 'Group', exact: true }).click();
    const asked = () => JSON.parse(values.at(-1)?.get('filter') || 'null');
    const month = term('created_at', { op: 'relative', span: 'this_month' });
    const active = term('status', { op: 'eq', value: 'active' });
    await expect.poll(() => JSON.stringify(asked()), { message: 'VALUES OF THE PAGE PERIOD' }).toContain(JSON.stringify(month));
    expect(JSON.stringify(asked()), 'VALUES OF THE TAB').toContain(JSON.stringify(active));
    await expect.poll(() => JSON.stringify(last()), { message: 'the list asks for the same rows' }).toBe(JSON.stringify(asked()));
    await page.getByRole('radio', { name: 'All time' }).click();
    await expect.poll(asked).toEqual(active);
    const before = values.length;
    await page.getByRole('button', { name: 'Read the learners again' }).first().click();
    await expect.poll(() => values.length, { message: 'VALUES READ AGAIN WITH THEIR LIST' }).toBe(before + 1);
    expect(seen).toEqual([]);
  });

  test(`${name} VALUES: a late answer never replaces the one asked after it`, async ({ page }) => {
    const { seen, values, late } = await open(page, base, undefined, 'tue');
    const panel = page.getByRole('region', { name: 'Find learners' });
    if (name === 'web') await panel.locator('[data-kind="values"] summary').click();
    else await panel.getByRole('button', { name: 'Group', exact: true }).click();
    const box = panel.getByLabel('Group: Search');
    await box.fill('tue');
    await expect.poll(() => values.some((v) => v.get('find') === 'tue')).toBe(true);
    await box.fill('thu');
    await expect(panel.getByText(/Thursday group/)).toBeVisible();
    await expect.poll(() => late.done).toBe(true);
    await page.waitForTimeout(200);
    await expect(panel.getByText(/Late group/), 'A LATE ANSWER IS SHOWN').toHaveCount(0);
    await expect(panel.getByText(/Thursday group/)).toBeVisible();
    expect(seen).toEqual([]);
  });
}
