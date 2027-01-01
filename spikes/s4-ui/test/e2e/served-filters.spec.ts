// k-filter-ui (ADR 039): the filters an agency chose reach the filter panel. Oakridge's learners page carries a panel of
// its own; the records API is mocked, its /v1/screens/learner/live serving the agency's filters for that panel: a
// picked set with a default, a reference whose values are those in use (read from /v1/records/learner/values), a
// locked one, one under More filters, and a number range the renderer does not draw yet. They replace the page's own
// fields, apply their defaults on first open, Reset returns to them, and the locked one cannot move. At 375, 768 and
// 1440 px on the web and at 375 px native, by keyboard and by the names a screen reader reads.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB, horizontalOverflow } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const C1 = '00000000-0000-4000-8000-0000000c0001';
const C2 = '00000000-0000-4000-8000-0000000c0002';
const C3 = '00000000-0000-4000-8000-0000000c0003';
// a group no learner is in, and one nobody can read
const C9 = '00000000-0000-4000-8000-0000000c0009';
const C8 = '00000000-0000-4000-8000-0000000c0008';
const PANEL = {
  type: 'block',
  id: 'panel',
  block: 'filter-panel@1',
  props: { targets: ['list'], title: 'Find learners', fields: [{ field: 'birth_date', kind: 'date_range' }, { field: 'level', kind: 'chips' }], more_after: 1 },
};
const ITEMS = [
  { id: 'f_stage', field: 'level', look: 'chips', op: 'in', label: 'School stage', values: { pick: ['high', 'primary'] }, default: ['high'] },
  { id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', values: 'in_use' },
  { id: 'f_taught', field: 'mode', look: 'chips', op: 'in', label: 'Taught', default: ['remote'], locked: true },
  { id: 'f_joined', field: 'created_at', look: 'date_shortcuts', op: 'relative', label: 'Joined', place: 'more' },
  { id: 'f_count', field: 'birth_date', look: 'range', op: 'range', label: 'Not drawn yet' },
];
const START = { and: [{ field: 'level', op: 'in', values: ['high'] }, { field: 'mode', op: 'in', values: ['remote'] }] };

type Opts = { views?: unknown[]; noMeta?: string[]; readModel?: unknown[]; busy?: number; heldMs?: number; emptyUnder?: boolean; refuse?: boolean; goodReads?: number; listFails?: boolean; refuseHeld?: boolean };
async function setUp(page: Page, items: unknown[] | null = ITEMS, o: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(PANEL));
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
  const filters: (string | null)[] = [];
  const values: string[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') {
      const filters = items === null ? [] : [{ page: 'page.learners', node: 'panel', items }];
      return json(route, 200, { version: 3, nodes: [], labels: {}, menu: {}, filters });
    }
    if (kind === 'meta') {
      if (!blueprints[entity] || o.noMeta?.includes(entity)) return json(route, 404, {});
      const m: any = meta(entity);
      if (entity === 'learner' && o.readModel) m.read_model = o.readModel;
      // the pack's table: `mode` and `group_id` are not offered in the page's own fields
      const ops = core.records?.[entity]?.operators ?? {};
      return json(route, 200, { ...m, list: { ...m.list, operators: ops, spans: ['today', 'this_week', 'this_month', 'last_days', 'next_days'] } });
    }
    if (kind === 'views') return json(route, 200, { items: o.views ?? [] });
    if (kind === 'records' && id === 'values') {
      values.push(u.search);
      // as the server: a column of the list only, and a filter on the field itself answers those values
      const field = u.searchParams.get('field') ?? '';
      if (field.includes('.') || !meta(entity).fields.some((x: any) => x.name === field)) return json(route, 422, { code: 'list.not_filterable', params: { field } });
      const asked = JSON.parse(u.searchParams.get('filter') ?? 'null');
      // review #469: the first `goodReads` reads of values are answered, the next ones are too slow
      if (o.goodReads !== undefined && o.goodReads-- <= 0) return json(route, 503, { code: 'filters.values_too_slow', params: {} });
      // review #469, 3: a held value read by itself is refused too
      if (o.refuseHeld && asked?.field === field && asked.op === 'in') return json(route, 500, { code: 'internal.error', params: {} });
      // the stages in use: only high-school learners
      if (field === 'level' && !JSON.stringify(asked ?? '').includes('"mode"')) return json(route, 200, { values: [{ value: 'high', label: 'high', count: 3 }].filter((x) => !(asked?.field === 'level') || asked.values.includes(x.value)), more: false });
      const all = [{ value: C2, label: 'Thursday group', count: 4 }, { value: C1, label: 'Tuesday group', count: 1 }, { value: C3, label: 'Friday group', count: 1 }];
      if (asked?.field === field && asked.op === 'in' && o.heldMs) await new Promise((r) => setTimeout(r, o.heldMs));
      if (asked?.field === field && asked.op === 'in') return json(route, 200, { values: all.filter((x) => asked.values.includes(x.value)), more: false });
      // under a parent's value (`mode`), only the Tuesday group has such learners
      if (JSON.stringify(asked ?? '').includes('"mode"')) {
        // the agency's reads of values are all taken: the first `busy` narrowed reads are answered busy
        if (o.busy && o.busy-- > 0) return json(route, 503, { code: 'filters.busy', params: {} });
        // a narrowed read that fails for good, or a parent's value no learner has
        if (o.refuse) return json(route, 500, { code: 'internal.error', params: {} });
        if (o.emptyUnder) return json(route, 200, { values: [], more: false });
        // a field with a list of its own: only adults are taught so
        if (field === 'level') return json(route, 200, { values: [{ value: 'adult', label: 'adult', count: 2 }], more: false });
        return json(route, 200, { values: [all[1]], more: false });
      }
      return json(route, 200, { values: all.slice(0, 2), more: true });
    }
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      // the list's reads fail until the test says otherwise, so its Retry reads everything on the page again
      if (o.listFails) return json(route, 500, { code: 'internal.error', params: {} });
      filters.push(u.searchParams.get('filter'));
      return json(route, 200, { items: [], total: 0, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    // a group read by its id, as the server answers a reader who sees it
    if (kind === 'records' && entity === 'cohort' && id === C9) return json(route, 200, { id: C9, name: 'Saturday group' });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { filters, values, last: () => JSON.parse(filters[filters.length - 1] ?? 'null') };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

for (const width of [768, 1440] as const)
  test(`SERVED web ${width}: the agency's filters replace the page's, start at their defaults, and Reset returns to them`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page);
    const errors = await open(page, WEB);
    const panel = page.getByRole('region', { name: 'Find learners' });
    const stage = panel.getByRole('group', { name: 'School stage' });
    await expect(stage.getByRole('button'), 'SERVED: THE AGENCY\'S FILTER SHOWS, ITS CHOICES IN ORDER').toHaveText(['high', 'primary']);
    await expect(panel.getByRole('group', { name: 'Birth date' }), 'SERVED: THE PAGE\'S OWN FIELDS ARE REPLACED').toHaveCount(0);
    await expect(panel.getByText('Not drawn yet'), 'SERVED: A FILTER THE PANEL CANNOT DRAW IS LEFT OUT').toHaveCount(0);
    // the defaults, on first open
    await expect.poll(api.last, { message: 'SERVED: THE DEFAULTS APPLY ON FIRST OPEN' }).toEqual(START);
    await expect(stage.getByRole('button', { name: 'high' })).toHaveAttribute('aria-pressed', 'true');
    // the values in use, read from the server, in its order
    const group = panel.getByLabel('Class group');
    await expect(group.locator('option'), 'SERVED: VALUES IN USE FROM THE SERVER').toHaveText(['Any', 'Thursday group', 'Tuesday group']);
    expect(api.values.some((q) => new URLSearchParams(q).get('field') === 'group_id')).toBe(true);
    // a locked filter: its value, fixed, said to a screen reader
    const taught = panel.getByRole('group', { name: 'Taught' });
    await expect(taught.getByRole('button', { name: 'remote' })).toHaveAttribute('aria-pressed', 'true');
    await expect(taught.getByRole('button', { name: 'remote' }), 'SERVED: A LOCKED FILTER CANNOT BE PRESSED').toBeDisabled();
    await expect(panel.locator('[data-locked="mode"] fieldset.fp-lock'), 'SERVED: A LOCKED FILTER IS SAID FIXED').toHaveAccessibleDescription('Fixed');
    // no Reset while the panel holds its defaults
    await expect(panel.getByRole('button', { name: 'Reset' })).toHaveCount(0);
    // by keyboard: a choice, then Reset
    await stage.getByRole('button', { name: 'primary' }).focus();
    await page.keyboard.press('Space');
    await group.selectOption({ label: 'Tuesday group' });
    await expect.poll(api.last).toEqual({ and: [{ field: 'level', op: 'in', values: ['high', 'primary'] }, { field: 'group_id', op: 'eq', value: C1 }, { field: 'mode', op: 'in', values: ['remote'] }] });
    // More filters holds the one placed there
    await panel.getByText('More filters').click();
    await expect(panel.getByRole('group', { name: 'More filters' }).getByRole('group', { name: 'Joined' }), 'SERVED: A FILTER UNDER MORE FILTERS').toBeVisible();
    await panel.getByRole('button', { name: 'Reset' }).focus();
    await page.keyboard.press('Enter');
    await expect.poll(api.last, { message: 'SERVED: RESET RETURNS TO THE DEFAULTS' }).toEqual(START);
    await expect(stage.getByRole('button', { name: 'primary' })).toHaveAttribute('aria-pressed', 'false');
    await expect(taught.getByRole('button', { name: 'remote' }), 'SERVED: RESET KEEPS THE LOCKED ONE').toHaveAttribute('aria-pressed', 'true');
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'SERVED: NO SIDEWAYS SCROLL').toBe(o.client);
    expect(errors).toEqual([]);
  });

test('SERVED web 375: in the sheet, the defaults hold, a locked filter is fixed, and Reset returns to the defaults', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  await expect.poll(api.last, { message: 'SERVED: THE DEFAULTS APPLY ON A PHONE TOO' }).toEqual(START);
  const button = page.getByRole('button', { name: /Find learners/ });
  await expect(button).toContainText('2 set');
  await button.focus();
  await page.keyboard.press('Enter');
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await sheet.getByRole('group', { name: 'School stage' }).getByRole('button', { name: 'primary' }).click();
  await expect(sheet.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' })).toBeDisabled();
  await sheet.getByRole('button', { name: 'Reset' }).click();
  await expect(sheet.getByRole('group', { name: 'School stage' }).getByRole('button', { name: 'primary' }), 'SERVED: RESET IN THE SHEET').toHaveAttribute('aria-pressed', 'false');
  await sheet.getByRole('button', { name: 'Apply' }).click();
  await expect(sheet).toHaveCount(0);
  await expect.poll(api.last, { message: 'SERVED: THE SHEET APPLIES THE DEFAULTS ON RESET' }).toEqual(START);
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'SERVED: NO SIDEWAYS SCROLL AT 375').toBe(o.client);
  expect(errors).toEqual([]);
});

test('SERVED web: a panel the agency left with no filters shows none, and a page they did not set keeps its own', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, []);
  const errors = await open(page, WEB);
  await expect(page.locator('[data-node="list"]')).toBeVisible();
  await expect(page.getByRole('region', { name: 'Find learners' }), 'SERVED: NO ITEMS, NO PANEL').toHaveCount(0);
  expect(errors).toEqual([]);
});

test('SERVED web: with no filters served the page keeps its own panel', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, null);
  await open(page, WEB);
  await expect(page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Birth date' }), 'SERVED: NO ENTRY KEEPS THE PAGE\'S OWN').toBeVisible();
});

test('SERVED native 375: the same filters, defaults, a fixed one and Reset', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await setUp(page);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const stage = panel.getByRole('group', { name: 'School stage' });
  await expect(stage.getByRole('button'), 'SERVED NATIVE: PICKED VALUES IN THEIR ORDER').toHaveText(['high', 'primary']);
  await expect(stage.getByRole('button', { name: 'high' }), 'SERVED NATIVE: THE DEFAULTS APPLY').toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('group', { name: 'Class group' }).getByRole('button'), 'SERVED NATIVE: VALUES IN USE').toHaveText(['Thursday group', 'Tuesday group']);
  await expect(panel.getByText('Fixed'), 'SERVED NATIVE: A LOCKED FILTER IS SAID FIXED').toBeVisible();
  const taught = panel.getByRole('group', { name: 'Taught' });
  await taught.getByRole('button', { name: 'remote' }).focus();
  await page.keyboard.press('Enter');
  await expect(taught.getByRole('button', { name: 'remote' }), 'SERVED NATIVE: A LOCKED FILTER DOES NOT MOVE').toHaveAttribute('aria-pressed', 'true');
  await stage.getByRole('button', { name: 'primary' }).click();
  await panel.getByRole('button', { name: 'Reset' }).click();
  await expect(stage.getByRole('button', { name: 'primary' }), 'SERVED NATIVE: RESET RETURNS TO THE DEFAULTS').toHaveAttribute('aria-pressed', 'false');
  await expect(stage.getByRole('button', { name: 'high' })).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('group', { name: 'Birth date' })).toHaveCount(0);
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'SERVED NATIVE: NO SIDEWAYS SCROLL').toBe(o.client);
  expect(errors).toEqual([]);
});

const TAUGHT = { id: 'f_taught', field: 'mode', look: 'chips', op: 'in', label: 'Taught', default: ['remote'], locked: true };
const LOCKED_ONLY = { field: 'mode', op: 'in', values: ['remote'] };

test('SERVED web 1440: a saved view, or none, keeps the locked filter', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const views = [
    { id: 'v-all', name: 'Everyone', definition: {} },
    { id: 'v-pri', name: 'Primary only', definition: { filter: { field: 'level', op: 'in', values: ['primary'] } } },
  ];
  const api = await setUp(page, [ITEMS[0], TAUGHT], { views });
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual(START);
  const picker = page.getByRole('combobox', { name: 'Saved views' });
  await picker.selectOption({ label: 'Primary only' });
  await expect.poll(api.last, { message: 'SERVED: A SAVED VIEW KEEPS THE LOCKED FILTER' }).toEqual({ and: [{ field: 'level', op: 'in', values: ['primary'] }, LOCKED_ONLY] });
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' })).toHaveAttribute('aria-pressed', 'true');
  await picker.selectOption({ label: 'Everyone' });
  await expect.poll(api.last, { message: 'SERVED: NO VIEW KEEPS THE LOCKED FILTER' }).toEqual(LOCKED_ONLY);
  expect(errors).toEqual([]);
});

test('SERVED web 768: a date shortcut default of any span is offered and applied', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const api = await setUp(page, [{ id: 'f_joined', field: 'created_at', look: 'date_shortcuts', op: 'relative', label: 'Joined', default: { span: 'last_days', n: 30 }, locked: true }]);
  const errors = await open(page, WEB);
  const joined = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Joined' });
  await expect(joined.getByRole('button', { name: 'Last 30 days' }), 'SERVED: A DEFAULT SPAN IS OFFERED').toHaveAttribute('aria-pressed', 'true');
  await expect.poll(api.last, { message: 'SERVED: A DEFAULT SPAN APPLIES' }).toEqual({ field: 'created_at', op: 'relative', span: 'last_days', n: 30 });
  expect(errors).toEqual([]);
});

test('SERVED web 768: picked words of a linked record\'s field are drawn as they are', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const api = await setUp(page, [{ id: 'f_gname', field: 'group_id.name', entity: 'cohort', look: 'list', op: 'in', label: 'Group name', values: { pick: ['Tuesday group', 'Thursday group'] }, default: ['Tuesday group'], locked: true }]);
  const errors = await open(page, WEB);
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Group name' });
  await expect(g.getByRole('button'), 'SERVED: PICKED WORDS ARE DRAWN').toHaveText(['Tuesday group', 'Thursday group']);
  await expect(g.getByRole('button', { name: 'Tuesday group' })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(api.last).toEqual({ field: 'group_id.name', op: 'in', values: ['Tuesday group'] });
  expect(api.values.some((q) => new URLSearchParams(q).get('field') === 'group_id.name'), 'SERVED: THE VALUES ROUTE IS NOT ASKED FOR A LINKED FIELD').toBe(false);
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a default past the first values read shows by name', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [{ id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', default: C3, locked: true }]);
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'eq', value: C3 });
  const group = page.getByRole('region', { name: 'Find learners' }).getByLabel('Class group');
  await expect(group, 'SERVED: A HELD VALUE PAST THE FIRST READ IS SHOWN').toHaveValue(C3);
  await expect(group.locator('option:checked')).toHaveText('Friday group');
  expect(errors).toEqual([]);
});

// review #452, 1: a record no row holds is named from the record, never shown by its id
const NO_ROW_GROUP = { id: 'f_group', field: 'group_id', look: 'chips', op: 'in', label: 'Class group', values: 'in_use', default: [C9, C8] };
const NO_ID = /00000000-/;

test('SERVED web 1440: a default record no row holds is named from the record, one not read by a plain word', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [NO_ROW_GROUP]);
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [C9, C8] });
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Class group' });
  await expect(g.getByRole('button'), 'SERVED: A HELD RECORD IS NAMED, NEVER BY ITS ID').toHaveText(['Thursday group', 'Tuesday group', 'Saturday group', 'A record not found']);
  await expect(g.getByRole('button', { name: 'Saturday group' })).toHaveAttribute('aria-pressed', 'true');
  expect(errors).toEqual([]);
});

test('SERVED web 768: a list default no row holds is named, and its id never shows while it is read', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  const api = await setUp(page, [{ id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', values: 'in_use', default: C9 }]);
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'eq', value: C9 });
  const group = page.getByRole('region', { name: 'Find learners' }).getByLabel('Class group');
  await expect(group.locator('option:checked'), 'SERVED: A HELD RECORD IN A LIST IS NAMED').toHaveText('Saturday group');
  await expect(group.locator('option')).toHaveText(['Any', 'Thursday group', 'Tuesday group', 'Saturday group']);
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a held value past the first read never flashes its id while it is read', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [{ ...NO_ROW_GROUP, default: [C3] }], { heldMs: 1500 });
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [C3] });
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Class group' });
  await expect(g.getByRole('button', { name: 'Tuesday group' })).toBeVisible();
  // while the held value is read, it is drawn by a word
  await expect(g.getByRole('button'), 'SERVED: NO ID WHILE A HELD VALUE IS READ').toHaveText(['Thursday group', 'Tuesday group', '…']);
  await expect(g, 'SERVED: NO ID WHILE A HELD VALUE IS READ').not.toContainText(NO_ID);
  await expect(g.getByRole('button', { name: 'Friday group' })).toHaveAttribute('aria-pressed', 'true');
  expect(errors).toEqual([]);
});

test('SERVED native 375: a default record no row holds is named, one not read by a plain word, no id', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const api = await setUp(page, [NO_ROW_GROUP]);
  const errors = await open(page, NATIVE);
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [C9, C8] });
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Class group' });
  await expect(g.getByRole('button'), 'SERVED NATIVE: A HELD RECORD IS NAMED, NEVER BY ITS ID').toHaveText(['Thursday group', 'Tuesday group', 'Saturday group', 'A record not found']);
  await expect(g).not.toContainText(NO_ID);
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a linked record whose metadata cannot be read stops no other default', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [TAUGHT, { id: 'f_gname', field: 'group_id.name', entity: 'cohort', look: 'text', op: 'contains', label: 'Group name' }], { noMeta: ['cohort'] });
  const errors = await open(page, WEB);
  await expect.poll(api.last, { message: 'SERVED: A FAILED LINKED META STOPS NO DEFAULT' }).toEqual(LOCKED_ONLY);
  expect(errors).toEqual([]);
});

test('SERVED native 375: a locked text filter cannot be typed into', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await setUp(page, [{ id: 'f_name', field: 'first_name', look: 'text', op: 'contains', label: 'Name', default: 'An', locked: true }]);
  const errors = await open(page, NATIVE);
  const box = page.getByRole('region', { name: 'Find learners' }).getByRole('textbox', { name: 'Name', exact: true });
  await expect(box).toHaveValue('An');
  await box.focus();
  await page.keyboard.type('zz');
  await page.keyboard.press('Enter');
  await expect(box, 'SERVED NATIVE: A LOCKED TEXT CANNOT BE TYPED INTO').toHaveValue('An');
  expect(errors).toEqual([]);
});

const PROGRAMME = { id: 'f_prog', field: 'programme_label', look: 'list', op: 'in', label: 'Programme', values: { pick: ['Maths', 'Reading'] }, default: ['Maths'], locked: true };
const READ_MODEL = [{ name: 'programme_label', type: 'text', label: 'Programme' }];
const NO_ADULT = { id: 'f_stage', field: 'level', look: 'chips', op: 'in', label: 'School stage', values: 'in_use', default: ['adult'] };

test('SERVED web 1440: a picked set on a read-model column is drawn by its words, as its default filters the list', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [PROGRAMME, { ...PROGRAMME, id: 'f_prog1', field: 'programme_label', op: 'eq', look: 'list', default: undefined, locked: undefined }], { readModel: READ_MODEL });
  const errors = await open(page, WEB);
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'Programme' });
  await expect(g.getByRole('button'), 'SERVED: A READ-MODEL PICKED SET IS DRAWN').toHaveText(['Maths', 'Reading']);
  await expect(g.getByRole('button', { name: 'Maths' })).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(api.last).toEqual({ field: 'programme_label', op: 'in', values: ['Maths'] });
  expect(api.values.some((q) => new URLSearchParams(q).get('field') === 'programme_label'), 'SERVED: THE VALUES ROUTE IS NOT ASKED FOR A READ-MODEL COLUMN').toBe(false);
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

test('SERVED web 768: a picked set on a read-model column, one value at a time, offers its words', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, [{ ...PROGRAMME, op: 'eq', default: undefined, locked: undefined }], { readModel: READ_MODEL });
  const errors = await open(page, WEB);
  const g = page.getByRole('region', { name: 'Find learners' }).getByLabel('Programme');
  await expect(g.locator('option'), 'SERVED: A READ-MODEL PICKED SET IS OFFERED ONE AT A TIME').toHaveText(['Any', 'Maths', 'Reading']);
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a linked record\'s reference is not drawn, nor does its default filter the list', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [TAUGHT, { id: 'f_site', field: 'group_id.site_id', entity: 'cohort', look: 'list', op: 'in', label: 'Group site', values: { pick: [C1] }, default: [C1] }]);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect.poll(api.last, { message: 'SERVED: A LEFT-OUT FILTER\'S DEFAULT DOES NOT APPLY' }).toEqual(LOCKED_ONLY);
  await expect(panel.getByRole('group', { name: 'Group site' }), 'SERVED: A LINKED REFERENCE IS LEFT OUT').toHaveCount(0);
  await expect(panel.getByText(/^00000000-/)).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a default that no row holds is still drawn, pressed, with Reset to nothing else', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, [NO_ADULT]);
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['adult'] });
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'School stage' });
  await expect(g.getByRole('button', { name: 'adult' }), 'SERVED: A DEFAULT NO ROW HOLDS IS DRAWN').toHaveAttribute('aria-pressed', 'true');
  await expect(g.getByRole('button', { name: 'high' })).toHaveAttribute('aria-pressed', 'false');
  // pressed by keyboard, the in-use value joins it
  await g.getByRole('button', { name: 'high' }).focus();
  await page.keyboard.press('Space');
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['adult', 'high'] });
  expect(errors).toEqual([]);
});

test('SERVED native 375: a default that no row holds is still drawn, pressed, next to the values in use', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const api = await setUp(page, [NO_ADULT]);
  const errors = await open(page, NATIVE);
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['adult'] });
  const g = page.getByRole('region', { name: 'Find learners' }).getByRole('group', { name: 'School stage' });
  // the values read hold only 'high'; 'adult' is drawn because the panel holds it. Until they are read the field's own
  // closed list is drawn, which holds both and more: the whole list is asked for first, so that moment proves nothing
  await expect(g.getByRole('button'), 'SERVED NATIVE: A HELD DEFAULT NO ROW HOLDS IS DRAWN').toHaveText(['high', 'adult']);
  await expect(g.getByRole('button', { name: 'high' }), 'SERVED NATIVE: THE VALUES IN USE ARE DRAWN').toHaveAttribute('aria-pressed', 'false');
  await expect(g.getByRole('button', { name: 'adult' })).toHaveAttribute('aria-pressed', 'true');
  expect(errors).toEqual([]);
});

test('SERVED web 1440: a saved view the panel cannot show keeps the locked filter, sent with it', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const views = [{ id: 'v-act', name: 'Active ones', definition: { filter: { field: 'status', op: 'eq', value: 'active' } } }];
  const api = await setUp(page, [ITEMS[0], TAUGHT], { views });
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual(START);
  await page.getByRole('combobox', { name: 'Saved views' }).selectOption({ label: 'Active ones' });
  await expect.poll(api.last, { message: 'SERVED: A VIEW THE PANEL CANNOT SHOW KEEPS THE LOCKED FILTER' }).toEqual({ and: [{ field: 'status', op: 'eq', value: 'active' }, LOCKED_ONLY] });
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' })).toHaveAttribute('aria-pressed', 'true');
  expect(errors).toEqual([]);
});

test('SERVED native 375: a read-model picked set is drawn, a linked reference left out, a default no row holds drawn', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  const api = await setUp(page, [PROGRAMME, NO_ADULT, { id: 'f_site', field: 'group_id.site_id', entity: 'cohort', look: 'list', op: 'in', label: 'Group site', values: { pick: [C1] }, default: [C1] }], { readModel: READ_MODEL });
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Programme' }).getByRole('button'), 'SERVED NATIVE: A READ-MODEL PICKED SET IS DRAWN').toHaveText(['Maths', 'Reading']);
  await expect(panel.getByRole('group', { name: 'School stage' }).getByRole('button', { name: 'adult' }), 'SERVED NATIVE: A DEFAULT NO ROW HOLDS IS DRAWN').toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('group', { name: 'Group site' })).toHaveCount(0);
  await expect.poll(api.last, { message: 'SERVED NATIVE: ONLY DRAWN DEFAULTS APPLY' }).toEqual({ and: [{ field: 'programme_label', op: 'in', values: ['Maths'] }, { field: 'level', op: 'in', values: ['adult'] }] });
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

const LINKED = [
  { id: 'f_mode', field: 'mode', look: 'chips', op: 'in', label: 'Taught' },
  { id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', parent: 'f_mode' },
  { id: 'f_out', field: 'level', look: 'chips', op: 'not_in', label: 'Leave out stage' },
];

for (const width of [768, 1440] as const)
  test(`LINKED web ${width}: a linked filter's choices follow its parent, which clears it; a not_in filter says so and sends it`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page, LINKED);
    const errors = await open(page, WEB);
    const panel = page.getByRole('region', { name: 'Find learners' });
    const group = panel.getByLabel('Class group');
    await expect(group.locator('option')).toHaveText(['Any', 'Thursday group', 'Tuesday group']);
    await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
    await expect(group.locator('option'), 'LINKED: THE CHOICES FOLLOW THE PARENT').toHaveText(['Any', 'Tuesday group']);
    const under = api.values.map((q) => new URLSearchParams(q)).find((q) => q.get('field') === 'group_id' && (q.get('filter') ?? '').includes('remote'));
    expect(JSON.parse(under!.get('filter')!), 'LINKED: READ UNDER THE PARENT\'S VALUE').toEqual({ field: 'mode', op: 'in', values: ['remote'] });
    await group.selectOption({ label: 'Tuesday group' });
    await expect.poll(api.last).toEqual({ and: [{ field: 'mode', op: 'in', values: ['remote'] }, { field: 'group_id', op: 'eq', value: C1 }] });
    // the parent changes: the child is cleared
    await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'in_person' }).click();
    await expect.poll(api.last, { message: 'LINKED: A CHANGED PARENT CLEARS ITS CHILD' }).toEqual({ field: 'mode', op: 'in', values: ['remote', 'in_person'] });
    await expect(group).toHaveValue('');
    // not_in: said to a screen reader, and sent
    const out = panel.getByRole('group', { name: 'Leave out stage' });
    await expect(out, 'NOT_IN: SAID LEFT OUT').toHaveAccessibleDescription('The chosen ones are left out.');
    await out.getByRole('button', { name: 'adult' }).focus();
    await page.keyboard.press('Space');
    await expect.poll(async () => (await api.last())?.and?.[1], { message: 'NOT_IN: SENT' }).toEqual({ field: 'level', op: 'not_in', values: ['adult'] });
    const o = await horizontalOverflow(page);
    expect(o.scroll).toBe(o.client);
    expect(errors).toEqual([]);
  });

test('LINKED web 375: in the sheet a linked filter follows its parent', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  await setUp(page, LINKED);
  const errors = await open(page, WEB);
  await page.getByRole('button', { name: /Find learners/ }).click();
  const sheet = page.getByRole('dialog', { name: 'Find learners' });
  await sheet.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
  await expect(sheet.getByLabel('Class group').locator('option'), 'LINKED: THE SHEET\'S CHOICES FOLLOW THE PARENT').toHaveText(['Any', 'Tuesday group']);
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

test('LINKED web 1440: a busy read of narrowed choices is asked again, and the whole list is never offered meanwhile', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  // a child with a list of its own: the whole list could show before the narrowed one is read
  const own = [LINKED[0], { id: 'f_level', field: 'level', look: 'chips', op: 'in', label: 'Stage', parent: 'f_mode' }];
  const api = await setUp(page, own, { busy: 2 });
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const stage = panel.getByRole('group', { name: 'Stage' });
  // nothing in the parent: the whole list, read from nobody
  await expect(stage.getByRole('button')).not.toHaveCount(0);
  const whole = await stage.getByRole('button').allTextContents();
  expect(whole.length, 'LINKED: NOTHING IN THE PARENT, THE WHOLE LIST SHOWN').toBeGreaterThan(1);
  await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
  // asked twice busy, the narrowed read takes most of a second: meanwhile the whole list is never offered
  await page.waitForTimeout(300);
  expect(await stage.getByRole('button').count(), 'LINKED: NO WHOLE LIST WHILE THE NARROWED ONE IS READ').toBe(0);
  await expect(stage.getByRole('button'), 'LINKED: A BUSY READ IS ASKED AGAIN').toHaveText(['adult']);
  expect(api.values.filter((q) => new URLSearchParams(q).get('field') === 'level').length).toBe(3);
  expect(errors).toEqual([]);
});

// review #454: a parent's value that leaves nothing, and a narrowed read that fails, for a chips and a one-choice child
const EMPTY_KIDS = [LINKED[0], LINKED[1], { id: 'f_level', field: 'level', look: 'chips', op: 'in', label: 'Stage', parent: 'f_mode' }];
const HELD_KIDS = [{ ...LINKED[0], default: ['remote'] }, { ...LINKED[1], default: C1 }, { ...EMPTY_KIDS[2], default: ['adult'] }];
const NOT_READ = 'The choices could not be read.';

test('LINKED web 768: a parent value that leaves nothing is said, for a list and for chips', async ({ page }) => {
  await page.setViewportSize({ width: 768, height: 900 });
  await setUp(page, EMPTY_KIDS, { emptyUnder: true });
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
  const group = panel.getByLabel('Class group');
  await expect(group.locator('option')).toHaveText(['Any']);
  await expect(group, 'LINKED: A LIST LEFT WITH NOTHING SAYS SO').toHaveAccessibleDescription('None for this choice.');
  await expect(panel.getByRole('group', { name: 'Stage' }), 'LINKED: CHIPS LEFT WITH NOTHING SAY SO').toContainText('None for this choice.');
  expect(errors).toEqual([]);
});

test('LINKED native 375: a parent value that leaves nothing is said, for a list and for chips', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await setUp(page, EMPTY_KIDS, { emptyUnder: true });
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
  await expect(panel.getByRole('group', { name: 'Class group' }), 'LINKED NATIVE: A LIST LEFT WITH NOTHING SAYS SO').toContainText('None for this choice.');
  await expect(panel.getByRole('group', { name: 'Stage' }), 'LINKED NATIVE: CHIPS LEFT WITH NOTHING SAY SO').toContainText('None for this choice.');
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

test('LINKED web 1440: a narrowed read that failed draws what each child holds, and says the choices could not be read', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const api = await setUp(page, HELD_KIDS, { refuse: true });
  const errors = await open(page, WEB);
  await expect.poll(api.last).toEqual({ and: [{ field: 'mode', op: 'in', values: ['remote'] }, { field: 'group_id', op: 'eq', value: C1 }, { field: 'level', op: 'in', values: ['adult'] }] });
  const panel = page.getByRole('region', { name: 'Find learners' });
  const group = panel.getByLabel('Class group');
  await expect(group.locator('option:checked'), 'LINKED: A FAILED READ STILL DRAWS THE HELD VALUE').toHaveText('Tuesday group');
  await expect(group, 'LINKED: A FAILED READ IS SAID').toHaveAccessibleDescription(NOT_READ);
  const stage = panel.getByRole('group', { name: 'Stage' });
  await expect(stage.getByRole('button', { name: 'adult' }), 'LINKED: FAILED CHIPS DRAW THE HELD VALUE').toHaveAttribute('aria-pressed', 'true');
  await expect(stage, 'LINKED: FAILED CHIPS SAY SO').toHaveAccessibleDescription(NOT_READ);
  expect(errors).toEqual([]);
});

// review #469, 1: a read of the choices that fails after one that was answered keeps the choices and the choice read
// before; 2: a first read that fails on a filter with no parent says so; 3: a held record whose own read fails too is
// named from the record
for (const width of [768, 1440] as const)
  test(`SERVED web ${width}: a failed read again keeps the choices read before, and the choice`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const o: Opts = { listFails: true };
    const api = await setUp(page, [{ id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', default: C2 }], o);
    const errors = await open(page, WEB);
    const group = page.getByRole('region', { name: 'Find learners' }).getByLabel('Class group');
    await expect(group.locator('option')).toHaveText(['Any', 'Thursday group', 'Tuesday group']);
    const n = api.values.length;
    // from now on the list is read and the choices are too slow
    o.listFails = false;
    o.goodReads = 0;
    await page.locator('[data-node="list"] [data-retry]').click();
    await expect.poll(() => api.values.length, { message: 'the choices are read again' }).toBeGreaterThan(n);
    await expect.poll(api.last).toEqual({ field: 'group_id', op: 'eq', value: C2 });
    await expect(group.locator('option'), 'REVIEW 469: A FAILED READ AGAIN KEEPS THE CHOICES').toHaveText(['Any', 'Thursday group', 'Tuesday group']);
    await expect(group, 'REVIEW 469: A FAILED READ AGAIN KEEPS THE CHOICE').toHaveValue(C2);
    expect(errors).toEqual([]);
  });

test('SERVED web 1440: a first read of the choices that fails, on a filter with no parent, says so', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, [{ id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group' }], { goodReads: 0 });
  const errors = await open(page, WEB);
  const group = page.getByRole('region', { name: 'Find learners' }).getByLabel('Class group');
  await expect(group, 'REVIEW 469: A FIRST FAILED READ IS SAID').toHaveAccessibleDescription(NOT_READ);
  expect(errors).toEqual([]);
});

test('LINKED web 1440: a held record whose own read fails too is named from the record', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await setUp(page, [{ ...LINKED[0], default: ['remote'] }, { ...LINKED[1], default: C9 }], { refuse: true, refuseHeld: true });
  const errors = await open(page, WEB);
  const group = page.getByRole('region', { name: 'Find learners' }).getByLabel('Class group');
  await expect(group.locator('option:checked'), 'REVIEW 469: A HELD RECORD NOT READ BY VALUE IS NAMED FROM THE RECORD').toHaveText('Saturday group');
  await expect(group).toHaveAccessibleDescription(NOT_READ);
  expect(errors).toEqual([]);
});

test('LINKED native 375: a narrowed read that failed draws what each child holds, and says so', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 900 });
  await setUp(page, HELD_KIDS, { refuse: true });
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const group = panel.getByRole('group', { name: 'Class group' });
  await expect(group.getByRole('button', { name: 'Tuesday group' }), 'LINKED NATIVE: A FAILED READ STILL DRAWS THE HELD VALUE').toHaveAttribute('aria-pressed', 'true');
  await expect(group, 'LINKED NATIVE: A FAILED READ IS SAID').toHaveAccessibleDescription(NOT_READ);
  await expect(panel.getByRole('group', { name: 'Stage' }).getByRole('button', { name: 'adult' })).toHaveAttribute('aria-pressed', 'true');
  const o = await horizontalOverflow(page);
  expect(o.scroll).toBe(o.client);
  expect(errors).toEqual([]);
});

for (const width of [375, 768] as const)
test(`LINKED native ${width}: a linked filter follows its parent and is cleared by it; not_in says so`, async ({ page }) => {
  await page.setViewportSize({ width, height: 900 });
  await setUp(page, LINKED);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const group = panel.getByRole('group', { name: 'Class group' });
  await expect(group.getByRole('button')).toHaveText(['Thursday group', 'Tuesday group']);
  await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'remote' }).click();
  await expect(group.getByRole('button'), 'LINKED NATIVE: THE CHOICES FOLLOW THE PARENT').toHaveText(['Tuesday group']);
  await group.getByRole('button', { name: 'Tuesday group' }).click();
  await expect(group.getByRole('button', { name: 'Tuesday group' })).toHaveAttribute('aria-pressed', 'true');
  await panel.getByRole('group', { name: 'Taught' }).getByRole('button', { name: 'in_person' }).click();
  await expect(group.getByRole('button', { name: 'Tuesday group' }), 'LINKED NATIVE: A CHANGED PARENT CLEARS ITS CHILD').toHaveAttribute('aria-pressed', 'false');
  await expect(panel.getByText('The chosen ones are left out.'), 'NOT_IN NATIVE: SAID LEFT OUT').toBeVisible();
  await expect(panel.getByRole('group', { name: 'Leave out stage' }), 'NOT_IN NATIVE: THE GROUP IS DESCRIBED').toHaveAccessibleDescription('The chosen ones are left out.');
  const o = await horizontalOverflow(page);
  expect(o.scroll, 'LINKED NATIVE: NO SIDEWAYS SCROLL').toBe(o.client);
  expect(errors).toEqual([]);
});

for (const [kind, base, width] of [['web', WEB, 1440], ['native', NATIVE, 375]] as const)
  test(`SERVED ${kind} ${width}: a default whose choices could not be read is named, never "Any"`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page, [{ id: 'f_group', field: 'group_id', look: 'list', op: 'eq', label: 'Class group', default: C9 }], { goodReads: 0 });
    await open(page, base);
    await expect.poll(api.last).toEqual({ field: 'group_id', op: 'eq', value: C9 });
    const panel = page.getByRole('region', { name: 'Find learners' });
    await expect(panel).toContainText('The choices could not be read.');
    const said = kind === 'web' ? panel.getByLabel('Class group').locator('option:checked') : panel.getByRole('group', { name: 'Class group' }).getByRole('button', { pressed: true });
    await expect(said, `SERVED: WHAT FILTERS THE LIST IS NAMED, ${kind}`).toHaveText('Saturday group');
  });
