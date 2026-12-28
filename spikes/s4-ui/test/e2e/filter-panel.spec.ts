// filter-panel@1 (block B1) in the browser, web and native harness: each widget kind sends its one operator as the
// list's `filter` argument the moment it changes, Clear sends none, a filter set elsewhere is reported rather than
// half shown, and a kind or field the build does not know renders nothing (no error). The panel is added to oakridge's
// learners page in the compiled bundle; the records API is mocked, its meta serving the kernel's operator table.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, compileTheme, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB' });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const COHORTS = [
  { id: '00000000-0000-4000-8000-0000000c0001', name: 'Tuesday group' },
  { id: '00000000-0000-4000-8000-0000000c0002', name: 'Thursday group' },
];
const PANEL = {
  type: 'block',
  id: 'panel',
  block: 'filter-panel@1',
  props: {
    targets: ['list'],
    title: 'Find learners',
    fields: [
      { field: 'level', kind: 'chips' },
      { field: 'birth_date', kind: 'date_range' },
      { field: 'created_at', kind: 'presets', presets: ['today', { span: 'last_days', n: 7 }] },
      { field: 'group_id', kind: 'ref', query: 'q.cohorts.list', value: 'id', option_label: 'name' },
    ],
  },
};

/** oakridge's learners page with the panel first; `doc` may alter the compiled document (what an older or newer
 *  server would send). Returns the `filter` argument of every learner list read. */
async function setUp(page: Page, doc: (d: any) => void = () => {}, metaOf: (entity: string, m: any) => void = () => {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(PANEL));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    const d = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc;
    doc(d);
    return json(route, 200, d);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const filters: (string | null)[] = [];
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      const ops = core.records?.[entity]?.operators ?? {};
      const out = { ...m, list: { ...m.list, operators: ops, spans: ['today', 'this_week', 'this_month', 'last_days', 'next_days'] } };
      metaOf(entity, out);
      return json(route, 200, out);
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'cohort' && !id) return json(route, 200, { items: COHORTS, total: COHORTS.length, can: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      filters.push(u.searchParams.get('filter'));
      return json(route, 200, { items: [], total: 0, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { filters, last: () => JSON.parse(filters[filters.length - 1] ?? 'null') };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}

test('web: each widget sends its operator as soon as it changes; Clear sends none', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Level' })).toBeVisible();
  await panel.getByRole('button', { name: 'middle' }).click();
  await panel.getByRole('button', { name: 'high' }).click();
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['middle', 'high'] });
  await expect(panel.getByRole('button', { name: 'high' })).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  // a range of whole days: `to` goes out as the day after (exclusive)
  const born = panel.getByRole('group', { name: 'Birth date' });
  await born.getByLabel('From').fill('2015-01-01');
  await born.getByLabel('To').fill('2015-12-31');
  await expect.poll(api.last).toEqual({ and: [{ field: 'level', op: 'in', values: ['middle', 'high'] }, { field: 'birth_date', op: 'range', from: '2015-01-01', to: '2016-01-01' }] });
  await panel.getByRole('button', { name: 'Last 7 days' }).click();
  await panel.getByLabel('Group').selectOption({ label: 'Thursday group' });
  await expect.poll(async () => (await api.last())?.and?.slice(2)).toEqual([
    { field: 'created_at', op: 'relative', span: 'last_days', n: 7 },
    { field: 'group_id', op: 'eq', value: COHORTS[1].id },
  ]);
  // pressing a preset again takes it off
  await panel.getByRole('button', { name: 'Last 7 days' }).click();
  await expect.poll(async () => (await api.last())?.and?.length).toBe(3);
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(api.last).toBe(null);
  await expect(panel.getByRole('button', { name: 'middle' })).toHaveAttribute('aria-pressed', 'false');
  await expect(panel.getByRole('button', { name: 'Clear' })).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('web: a kind or field the build does not know renders nothing, and the rest of the panel works', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  const api = await setUp(page, (d) => {
    const visit = (n: any) => {
      if (n?.id === 'panel') n.props.fields.push({ field: 'level', kind: 'slider' }, { field: 'shoe_size', kind: 'chips' }, { field: 'level', kind: 'yes_no' });
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(d.root);
  });
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Level' })).toHaveCount(1);
  await expect(panel.locator('[data-kind]')).toHaveCount(4);
  await panel.getByRole('button', { name: 'adult' }).click();
  await expect.poll(api.last).toEqual({ field: 'level', op: 'in', values: ['adult'] });
  expect(errors).toEqual([]);
});

test('web: a filter the panel cannot show (OR groups from the filter bar) is reported, and Clear removes it', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page);
  const errors = await open(page, WEB);
  const bar = page.getByRole('form', { name: 'Filters' });
  // the bar's alternative (OR) term on level
  await bar.getByRole('group', { name: 'Level' }).getByLabel('Level: Filters').selectOption('in');
  await bar.getByRole('group', { name: 'Level' }).getByRole('checkbox', { name: 'primary' }).check();
  await bar.locator('[data-or="0"]').click();
  await bar.locator('[data-group="0"] .filter-term').nth(1).locator('select').nth(1).selectOption('in');
  await bar.locator('[data-group="0"] .filter-term').nth(1).getByRole('checkbox', { name: 'adult' }).check();
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(async () => !!(await api.last())?.or).toBe(true);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('status')).toHaveText('A filter this panel cannot show is in use.');
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(api.last).toBe(null);
  await expect(panel.getByRole('status')).toHaveCount(0);
  expect(errors).toEqual([]);
});

// Native tables read the page's preloaded bindings only (no live records list yet), so nothing on native consumes the
// filter: this checks the widgets, their state and the fallback, not a request.
test('native: the same widgets, pressed states and count; unknown kinds render nothing', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, (d) => {
    const visit = (n: any) => {
      if (n?.id === 'panel') n.props.fields.push({ field: 'level', kind: 'slider' });
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(d.root);
  });
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const level = panel.getByRole('group', { name: 'Level' });
  await expect(level.getByRole('button')).toHaveText(['primary', 'middle', 'high', 'adult']);
  await level.getByRole('button', { name: 'primary' }).click();
  await expect(level.getByRole('button', { name: 'primary' })).toHaveAttribute('aria-pressed', 'true');
  await panel.getByRole('group', { name: 'Group' }).getByRole('button', { name: 'Tuesday group' }).click();
  await panel.getByLabel('Birth date: From').fill('2014-09-01');
  await expect(panel.getByRole('heading', { name: /3 set/ })).toBeVisible();
  await panel.getByRole('group', { name: 'Enrolled on' }).getByRole('button', { name: 'Last 7 days' }).click();
  await expect(panel.getByRole('heading', { name: /4 set/ })).toBeVisible();
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect(level.getByRole('button', { name: 'primary' })).toHaveAttribute('aria-pressed', 'false');
  await expect(panel.getByRole('button', { name: 'Clear' })).toHaveCount(0);
  await expect(panel.getByRole('group')).toHaveCount(4);
  expect(errors).toEqual([]);
});

// G76: "has a related record" (a yes/no over a reference) and fields folded behind "More filters" (`more_after`). The
// props go into the compiled document, as a server with the schema line sends them.
const withMore = (d: any) => {
  const visit = (n: any) => {
    if (n?.id === 'panel') {
      n.props.fields.push({ field: 'group_id', kind: 'yes_no', label: 'Has a group' });
      n.props.more_after = 2;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(d.root);
};

test('web: a yes/no over a reference sends is_not_empty / is_empty; fields past more_after fold behind More filters', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page, withMore);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Level' })).toBeVisible();
  const more = panel.locator('details[data-more]');
  await expect(more).not.toHaveAttribute('open');
  await expect(panel.getByRole('group', { name: 'Has a group' })).toBeHidden();
  await more.locator('summary').click();
  const has = panel.getByRole('group', { name: 'Has a group' });
  await has.getByRole('button', { name: 'Yes' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'is_not_empty' });
  await has.getByRole('button', { name: 'No' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'is_empty' });
  await expect(more.locator('summary')).toHaveText(/More filters.*1 set/);
  // the group picker on the same field keeps the answer, and adds its own term
  await panel.getByLabel('Group').selectOption({ label: 'Thursday group' });
  await expect.poll(api.last).toEqual({ and: [{ field: 'group_id', op: 'eq', value: COHORTS[1].id }, { field: 'group_id', op: 'is_empty' }] });
  await expect(has.getByRole('button', { name: 'No' })).toHaveAttribute('aria-pressed', 'true');
  await has.getByRole('button', { name: 'Any' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'eq', value: COHORTS[1].id });
  expect(errors).toEqual([]);
});

test('web: a saved presence filter opens More filters with the widget set', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, withMore);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.locator('details[data-more]')).not.toHaveAttribute('open');
  // the filter bar holds the same term; the panel reads it back into its folded widget
  const bar = page.getByRole('form', { name: 'Filters' });
  await bar.getByRole('group', { name: 'Group' }).getByLabel('Group: Filters').selectOption('is_not_empty');
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect(panel.locator('details[data-more]')).toHaveAttribute('open');
  await expect(panel.getByRole('group', { name: 'Has a group' }).getByRole('button', { name: 'Yes' })).toHaveAttribute('aria-pressed', 'true');
  expect(errors).toEqual([]);
});

test('native: More filters toggles the folded fields, and a presence yes/no counts', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, withMore);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const toggle = panel.getByRole('button', { name: /More filters/ });
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(panel.getByRole('group', { name: 'Has a group' })).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await panel.getByRole('group', { name: 'Has a group' }).getByRole('button', { name: 'Yes' }).click();
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  await expect(toggle).toHaveText(/1 set/);
  expect(errors).toEqual([]);
});

// G76 verification: a panel of the full 20 fields (FILTER_PANEL_MAX_FIELDS) on a people list, every one live; chips over
// a reference list the rows of a query (the cohorts) and send their ids; a yes/no over a boolean sends `eq` true or
// false. The extra learner fields (a boolean and 17 closed lists) are served by the mocked metadata, the server's
// operators with them, and the props go into the compiled document, as for the tests above.
const TAGS = Array.from({ length: 17 }, (_, i) => `tag${String(i + 1).padStart(2, '0')}`);
const twenty = (d: any) => {
  const visit = (n: any) => {
    if (n?.id === 'panel') {
      n.props.fields = [
        { field: 'level', kind: 'chips' },
        { field: 'group_id', kind: 'chips', query: 'q.cohorts.list', value: 'id', option_label: 'name' },
        { field: 'consent', kind: 'yes_no' },
        ...TAGS.map((t) => ({ field: t, kind: 'chips' })),
      ];
      n.props.more_after = 3;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(d.root);
};
const moreFields = (entity: string, m: any) => {
  if (entity !== 'learner') return;
  const field = (name: string, type: string, options: string[] = []) => ({ name, type, nullable: true, required: false, label: name === 'consent' ? 'Consent' : name.toUpperCase(), rules: options.length ? { options } : {}, ref: null, label_column: null, options: options.map((v) => ({ value: v, label: v })) });
  m.fields = [...m.fields, field('consent', 'bool'), ...TAGS.map((t) => field(t, 'text', ['a', 'b']))];
  m.list.filter = [...m.list.filter, 'consent', ...TAGS];
  m.list.operators = { ...m.list.operators, consent: ['eq'], ...Object.fromEntries(TAGS.map((t) => [t, ['eq', 'in', 'not_in']])) };
};

test('web: a 20-field panel on a people list: chips from a query, yes/no over a boolean, the 20th field filters', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 1200 });
  const api = await setUp(page, twenty, moreFields);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Level' })).toBeVisible();
  await panel.locator('details[data-more] summary').click();
  // every one of the 20 fields shows a widget
  await expect(panel.locator('fieldset.fp-field')).toHaveCount(20);
  // chips over a reference: the query's rows, sent as their ids
  const groups = panel.getByRole('group', { name: 'Group' });
  await expect(groups.getByRole('button')).toHaveText(COHORTS.map((c) => c.name));
  await groups.getByRole('button', { name: 'Thursday group' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [COHORTS[1].id] });
  // yes/no over a boolean: eq true, eq false, Any takes it off
  const consent = panel.getByRole('group', { name: 'Consent' });
  await consent.getByRole('button', { name: 'Yes' }).click();
  await expect.poll(async () => (await api.last())?.and?.[1]).toEqual({ field: 'consent', op: 'eq', value: true });
  await consent.getByRole('button', { name: 'No' }).click();
  await expect.poll(async () => (await api.last())?.and?.[1]).toEqual({ field: 'consent', op: 'eq', value: false });
  await consent.getByRole('button', { name: 'Any' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [COHORTS[1].id] });
  // the 20th field (tag17) filters like the first
  await panel.getByRole('group', { name: 'TAG17' }).getByRole('button', { name: 'b' }).click();
  await expect.poll(api.last).toEqual({ and: [{ field: 'group_id', op: 'in', values: [COHORTS[1].id] }, { field: 'tag17', op: 'in', values: ['b'] }] });
  expect(errors).toEqual([]);
});

test('native: the 20-field panel: chips from a query and yes/no over a boolean', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 1400 });
  const api = await setUp(page, twenty, moreFields);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByRole('button', { name: /More filters/ }).click();
  await panel.getByRole('group', { name: 'Group' }).getByRole('button', { name: 'Tuesday group' }).click();
  await expect.poll(api.last).toEqual({ field: 'group_id', op: 'in', values: [COHORTS[0].id] });
  await panel.getByRole('group', { name: 'Consent' }).getByRole('button', { name: 'No' }).click();
  await expect.poll(async () => (await api.last())?.and?.[1]).toEqual({ field: 'consent', op: 'eq', value: false });
  await panel.getByRole('group', { name: 'TAG17' }).getByRole('button', { name: 'a' }).click();
  await expect.poll(async () => (await api.last())?.and?.[2]).toEqual({ field: 'tag17', op: 'in', values: ['a'] });
  expect(errors).toEqual([]);
});

// G-PCA-17: a text widget sends the typed text with `contains` when Enter is pressed or the input is left, not on every
// key; Clear empties it. Native shows the same input and counts it.
const withText = (d: any) => {
  const visit = (n: any) => {
    if (n?.id === 'panel') n.props.fields.unshift({ field: 'last_name', kind: 'text' });
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(d.root);
};

test('web: G-PCA-17 A TEXT WIDGET SENDS CONTAINS ON ENTER OR BLUR, AND CLEAR EMPTIES IT', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const api = await setUp(page, withText);
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const box = panel.getByRole('searchbox', { name: 'Last name' });
  await expect(box).toHaveAttribute('placeholder', 'Contains…');
  await expect(panel.locator('[data-kind="text"]')).toHaveCount(1);
  await expect.poll(() => api.filters.length).toBeGreaterThan(0);
  const before = api.filters.length;
  await box.pressSequentially('Mar');
  await page.waitForTimeout(300);
  expect(api.filters.length, 'G-PCA-17 web: NO LIST REQUEST PER KEY').toBe(before);
  await box.press('Enter');
  await expect.poll(api.last).toEqual({ field: 'last_name', op: 'contains', value: 'Mar' });
  await box.fill(' Martin ');
  await panel.getByRole('button', { name: 'middle' }).click();
  await expect.poll(api.last).toEqual({ and: [{ field: 'last_name', op: 'contains', value: 'Martin' }, { field: 'level', op: 'in', values: ['middle'] }] });
  await expect(panel.getByRole('heading', { name: /2 set/ })).toBeVisible();
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect.poll(api.last).toBe(null);
  await expect(box).toHaveValue('');
  expect(errors).toEqual([]);
});

// G-PCW-49: the hint says what the widget's operator does: an exact match (`op: eq`) does not say "Contains…"
const withExactText = (d: any) => {
  const visit = (n: any) => {
    if (n?.id === 'panel') n.props.fields.unshift({ field: 'last_name', kind: 'text', op: 'eq' });
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(d.root);
};
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: G-PCW-49 AN EXACT TEXT WIDGET'S HINT SAYS EXACT`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    // the server serves `eq` on the field, so the panel keeps it
    const api = await setUp(page, withExactText, (entity: string, m: any) => {
      if (entity === 'learner') m.list.operators = { ...m.list.operators, last_name: [...new Set([...(m.list.operators?.last_name ?? []), 'eq'])] };
    });
    const errors = await open(page, base);
    const panel = page.getByRole('region', { name: 'Find learners' });
    const box = panel.locator('[data-kind="text"] input, input[aria-label="Last name"]').first();
    await expect(box, `G-PCW-49 ${name}: THE EXACT HINT`).toHaveAttribute('placeholder', 'Equal to…');
    await box.fill('Martin');
    await box.press('Enter');
    if (name === 'web') await expect.poll(api.last).toEqual({ field: 'last_name', op: 'eq', value: 'Martin' });
    expect(errors).toEqual([]);
  });

test('native: G-PCA-17 the text widget shows, applies on submit and counts as set', async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 900 });
  await setUp(page, withText);
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const box = panel.getByRole('group', { name: 'Last name' }).getByLabel('Last name');
  await box.fill('Mar');
  await box.press('Enter');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  await panel.getByRole('button', { name: 'Clear' }).click();
  await expect(box).toHaveValue('');
  expect(errors).toEqual([]);
});

/** G-PCL-7: the compiled document in French, with the core's plural and singular count texts. */
const inFrench = (d: any) => {
  d.key.locale = 'fr';
  Object.assign(d.strings, { 'filter.panel.count': '{n} actifs', 'filter.panel.count.one': '{n} actif' });
};

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${name}: G-PCL-7 one filter set reads in the singular ("1 actif")`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await setUp(page, inFrench);
    const errors = await open(page, base);
    const panel = page.getByRole('region', { name: 'Find learners' });
    await panel.getByRole('button', { name: 'middle' }).click();
    await expect(panel.getByRole('heading', { name: /1 actif$/ }), 'G-PCL-7 SINGULAR FOR ONE').toBeVisible();
    expect(errors).toEqual([]);
  });

test('web: G-PCL-11 a folded panel draws panel.background and panel.border (not the block\'s), with a chevron that turns', async ({ page }) => {
  const files: any = loadTenant(TENANT);
  const theme = { ...files.theme, set: { ...(files.theme?.set ?? {}), 'panel.background': '#fff4ec', 'panel.border': '#f6c7a3' } };
  await page.route(`**/theme/${TENANT}/*.json`, (route) => {
    const m = /^(light|dark|high-contrast)-(compact|comfortable|spacious)$/.exec(new URL(route.request().url()).pathname.split('/').pop()!.replace('.json', ''));
    return m ? json(route, 200, compileTheme(core.tokens, core.resolver, theme, m[1], m[2], files.packTheme)) : json(route, 404, {});
  });
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, (d) => {
    const visit = (n: any) => {
      if (n?.id === 'panel') n.props.collapsible = true;
      for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
    };
    visit(d.root);
  });
  const errors = await open(page, WEB);
  const panel = page.locator('details.filter-panel');
  await expect(panel).toBeVisible();
  const look = await panel.evaluate((el) => ({ bg: getComputedStyle(el).backgroundColor, border: getComputedStyle(el).borderTopColor }));
  expect(look).toEqual({ bg: 'rgb(255, 244, 236)', border: 'rgb(246, 199, 163)' });
  const turn = () => panel.locator(':scope > summary > .fp-chevron').evaluate((el) => getComputedStyle(el).transform);
  expect(await turn(), 'folded: points to the end').not.toBe('none');
  await panel.locator(':scope > summary').click();
  await expect(panel).toHaveAttribute('open', '');
  await expect.poll(turn, { message: 'open: points down' }).toBe('none');
  expect(errors).toEqual([]);
});

// G-PCW-23: a computed column (read model) is filtered as its own type. The learner's meta gains a computed date
// `next_lesson_on`, served with its operators; the panel adds a date range and presets over it.
const COMPUTED = { name: 'next_lesson_on', kind: 'computed', type: 'date', label: 'Next lesson' };
const withComputed = (fields: any[]) => (d: any) => {
  const visit = (n: any) => {
    if (n?.id === 'panel') n.props.fields.push(...fields);
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(d.root);
};
const computedMeta = (columns: any[], ops: Record<string, string[]>) => (entity: string, m: any) => {
  if (entity !== 'learner') return;
  m.read_model = [...(m.read_model ?? []), ...columns];
  Object.assign(m.list.operators, ops);
};

for (const width of [375, 768, 1440]) {
  test(`web: G-PCW-23 A COMPUTED DATE GETS ITS DATE WIDGETS AND FILTERS THE LIST at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(
      page,
      withComputed([{ field: 'next_lesson_on', kind: 'date_range' }, { field: 'next_lesson_on', kind: 'presets', presets: ['today', 'this_week'] }]),
      computedMeta([COMPUTED], { next_lesson_on: ['range', 'relative', 'is_empty', 'is_not_empty'] }),
    );
    const errors = await open(page, WEB);
    const panel = page.getByRole('region', { name: 'Find learners' });
    await expect(panel).toBeVisible();
    // a phone shows the panel as a button and a sheet (filter-sheet): the keyboard opens it, Apply sends the draft
    const sheet = (await panel.locator('[data-sheet]').count()) + (await page.locator('[data-sheet]').count()) > 0;
    let area = panel;
    if (sheet) {
      await panel.getByRole('button', { name: /Find learners/ }).focus();
      await page.keyboard.press('Enter');
      area = page.getByRole('dialog', { name: 'Find learners' });
    }
    const next = area.getByRole('group', { name: 'Next lesson' });
    await expect(next, 'G-PCW-23: a computed date is drawn with its label').toHaveCount(2);
    await next.first().getByLabel('From').fill('2027-01-04');
    await next.first().getByLabel('To').fill('2027-01-10');
    if (sheet) await area.locator('.fp-sheet-foot .primary').click();
    await expect.poll(api.last).toEqual({ field: 'next_lesson_on', op: 'range', from: '2027-01-04', to: '2027-01-11' });
    if (!sheet) {
      // a preset over the same field replaces the range (one value per field, as for a stored date)
      await next.nth(1).getByRole('button', { name: 'This week' }).click();
      await expect.poll(api.last).toEqual({ field: 'next_lesson_on', op: 'relative', span: 'this_week' });
      await expect(next.nth(1).getByRole('button', { name: 'This week' })).toHaveAttribute('aria-pressed', 'true');
      await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
    } else await expect(panel.getByRole('button', { name: /1 set/ })).toBeVisible();
    // no sideways scroll at this width
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });
}

test('web: G-PCW-23 a read-model column of no type, or one the server filters not, draws nothing', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(
    page,
    withComputed([{ field: 'mystery', kind: 'date_range' }, { field: 'unfiltered_on', kind: 'date_range' }, { field: 'next_lesson_on', kind: 'chips' }]),
    computedMeta([{ name: 'mystery', kind: 'computed', type: null, label: 'Mystery' }, { name: 'unfiltered_on', kind: 'computed', type: 'date', label: 'Unfiltered' }, COMPUTED], { mystery: ['range'], next_lesson_on: ['range', 'in'] }),
  );
  const errors = await open(page, WEB);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await expect(panel.getByRole('group', { name: 'Level' })).toBeVisible();
  await expect(panel.getByRole('group', { name: 'Mystery' })).toHaveCount(0);
  await expect(panel.getByRole('group', { name: 'Unfiltered' })).toHaveCount(0);
  // chips do not fit a date, computed or not
  await expect(panel.locator('[data-field="next_lesson_on"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('native: G-PCW-23 A COMPUTED DATE GETS ITS DATE WIDGET AND COUNTS AS SET', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 900 });
  const api = await setUp(page, withComputed([{ field: 'next_lesson_on', kind: 'date_range' }]), computedMeta([COMPUTED], { next_lesson_on: ['range'] }));
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  await panel.getByLabel('Next lesson: From').fill('2027-01-04');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  await expect.poll(api.last).toEqual({ field: 'next_lesson_on', op: 'range', from: '2027-01-04' });
  expect(errors).toEqual([]);
});

// A computed timestamp's range goes out as local midnights (RFC 3339), as a stored timestamp's: the terms take the
// column's type too, not only the widget.
const SEEN = { name: 'last_seen_at', kind: 'computed', type: 'timestamp', label: 'Last seen' };
for (const name of ['web', 'native'] as const) {
  test(`${name}: G-PCW-23 A COMPUTED TIMESTAMP SENDS LOCAL MIDNIGHTS`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const api = await setUp(page, withComputed([{ field: 'last_seen_at', kind: 'date_range' }]), computedMeta([SEEN], { last_seen_at: ['range'] }));
    const errors = await open(page, name === 'web' ? WEB : NATIVE);
    const panel = page.getByRole('region', { name: 'Find learners' });
    const from = name === 'web' ? panel.getByRole('group', { name: 'Last seen' }).getByLabel('From') : panel.getByLabel('Last seen: From');
    await from.fill('2027-01-04');
    await expect.poll(api.last).toEqual({ field: 'last_seen_at', op: 'range', from: '2027-01-03T23:00:00.000Z' });
    expect(errors).toEqual([]);
  });
}

// G-PCW-19: named ranges of a count (a read-model column): « Waiting » at 0, « Paired » at 1 or more, one pressed at a
// time, each sent as the count's `range`.
const PAIRS = { name: 'pairs', kind: 'count', type: 'int', label: 'Pairs' };
const MATCHING = { field: 'pairs', kind: 'ranges', label: 'Matching', ranges: [{ label: 'Waiting', from: 0, to: 1 }, { label: 'Paired', from: 1 }] };

for (const width of [375, 768, 1440]) {
  test(`web: G-PCW-19 NAMED RANGES OF A COUNT SEND ITS RANGE, ONE AT A TIME at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const api = await setUp(page, withComputed([MATCHING]), computedMeta([PAIRS], { pairs: ['eq', 'range'] }));
    const errors = await open(page, WEB);
    const panel = page.getByRole('region', { name: 'Find learners' });
    await expect(panel).toBeVisible();
    const sheet = (await page.locator('[data-sheet]').count()) > 0;
    let area = panel;
    if (sheet) {
      await panel.getByRole('button', { name: /Find learners/ }).focus();
      await page.keyboard.press('Enter');
      area = page.getByRole('dialog', { name: 'Find learners' });
    }
    const matching = area.getByRole('group', { name: 'Matching' });
    await expect(matching.getByRole('button')).toHaveText(['Waiting', 'Paired']);
    // the keyboard presses a range: focus and Space
    await matching.getByRole('button', { name: 'Waiting' }).focus();
    await page.keyboard.press('Space');
    await expect(matching.getByRole('button', { name: 'Waiting' })).toHaveAttribute('aria-pressed', 'true');
    if (sheet) await area.locator('.fp-sheet-foot .primary').click();
    await expect.poll(api.last).toEqual({ field: 'pairs', op: 'range', from: 0, to: 1 });
    if (sheet) {
      await panel.getByRole('button', { name: /Find learners/ }).click();
      area = page.getByRole('dialog', { name: 'Find learners' });
    }
    const m2 = area.getByRole('group', { name: 'Matching' });
    await m2.getByRole('button', { name: 'Paired' }).click();
    await expect(m2.getByRole('button', { name: 'Waiting' }), 'one range at a time').toHaveAttribute('aria-pressed', 'false');
    if (sheet) await area.locator('.fp-sheet-foot .primary').click();
    await expect.poll(api.last).toEqual({ field: 'pairs', op: 'range', from: 1 });
    if (!sheet) {
      await m2.getByRole('button', { name: 'Paired' }).click();
      await expect.poll(api.last, 'pressed again: none').toBe(null);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    expect(errors).toEqual([]);
  });
}

test('native: G-PCW-19 NAMED RANGES OF A COUNT SEND ITS RANGE AND COUNT AS SET', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 900 });
  const api = await setUp(page, withComputed([MATCHING]), computedMeta([PAIRS], { pairs: ['eq', 'range'] }));
  const errors = await open(page, NATIVE);
  const panel = page.getByRole('region', { name: 'Find learners' });
  const matching = panel.getByRole('group', { name: 'Matching' });
  await matching.getByRole('button', { name: 'Paired' }).click();
  await expect(matching.getByRole('button', { name: 'Paired' })).toHaveAttribute('aria-pressed', 'true');
  await expect(panel.getByRole('heading', { name: /1 set/ })).toBeVisible();
  await expect.poll(api.last).toEqual({ field: 'pairs', op: 'range', from: 1 });
  expect(errors).toEqual([]);
});
