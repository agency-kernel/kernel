// B9: calendar layers. Besides its own items (sessions), a calendar shows further sources (holidays, personal notes),
// each read with its own query, coloured by a tone of the registry (a legend), shown or hidden by the reader, and
// filtered by a value the reader picks where the layer offers one (a holiday layer's zone). A layer given as dates only (a holiday) has no time
// and covers each of its days. The layers are declared on the page (the calendar schema's `layers`, G55) and reach the
// renderer through the compiler.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB', viewport: { width: 1400, height: 900 } });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS: Record<string, any[]> = {
  occurrence: [{ id: 's1', title: 'Algebra', starts_at: '2027-03-16T16:00:00Z', ends_at: '2027-03-16T17:00:00Z', status: 'planned', time_zone: 'Europe/Paris' }],
  // a two-day holiday, as dates
  period: [
    { id: 'h1', name: 'Spring break', starts_on: '2027-03-18', ends_on: '2027-03-19', zone: 'B' },
    // a single day: starts and ends the same day
    { id: 'h2', name: 'Teacher day', starts_on: '2027-03-15', ends_on: '2027-03-15', zone: 'B' },
    // another zone's holiday
    { id: 'h3', name: 'Zone C break', starts_on: '2027-03-16', ends_on: '2027-03-16', zone: 'C' },
  ],
  // a personal note at a time
  availability: [{ id: 'n1', note: 'Dentist', valid_from: '2027-03-17T07:30:00Z' }],
};
const LAYERS = [
  // the reader's zone first (B), another on request; a colour of the registry
  { id: 'holidays', label: 'Holidays', query: 'q.holidays', event: { title: 'name', start: 'starts_on', end: 'ends_on' }, tone: 'category.2', choose: { field: 'zone', label: 'Holiday zone', options: ['A', 'B', 'C'], value: 'B' } },
  { id: 'notes', label: 'My notes', query: 'q.notes', event: { title: 'note', start: 'valid_from' }, default_on: false, tone: 'category.5' },
  // a source the server refuses: it shows nothing and breaks nothing, like one with no items
  { id: 'refused', label: 'Elsewhere', query: 'q.refused', event: { title: 'name', start: 'starts_on' } },
];

async function setUp(page: Page, edit: (cal: any) => void = () => {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries['q.holidays'] = { entity: 'period', kind: 'list', fields: ['id', 'name', 'starts_on', 'ends_on', 'zone'] };
  files.tenant.queries['q.notes'] = { entity: 'availability', kind: 'list', fields: ['id', 'note', 'valid_from'] };
  files.tenant.queries['q.refused'] = { entity: 'cohort', kind: 'list', fields: ['id', 'name', 'starts_on'] };
  for (const r of ['coordinator']) files.cedar.roles[r].queries.push('q.holidays', 'q.notes', 'q.refused');
  const cal = files.pages['page.calendar'].layout.children.find((n: any) => n.block === 'calendar@1');
  cal.props = { ...cal.props, layer_label: 'Sessions', layers: LAYERS };
  edit(cal);
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  const refused: string[] = [];
  const dated: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && !id) asked.push(`${entity} ${JSON.parse(u.searchParams.get('filter') ?? '{}').field}${u.searchParams.get('f.zone') ? ` zone=${u.searchParams.get('f.zone')}` : ''}`);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'cohort' && !id) return json(route, 403, { code: 'access.forbidden' });
    // the range bounds, typed as the kernel's filter takes them (G69): a date field takes `YYYY-MM-DD` only, an
    // instant field an RFC 3339 instant; anything else is a 422
    const f = JSON.parse(u.searchParams.get('filter') ?? 'null');
    if (kind === 'records' && !id && f?.op === 'range') {
      const type = String(blueprints[entity]?.fields?.find((x: any) => x.name === f.field)?.type ?? '');
      const ok = (v: string) => (type === 'date' ? /^\d{4}-\d{2}-\d{2}$/.test(v) : /^\d{4}-\d{2}-\d{2}T/.test(v));
      if (!ok(f.from) || !ok(f.to)) {
        refused.push(`${entity} ${f.field} ${f.from}..${f.to}`);
        return json(route, 422, { code: 'filter.invalid_value' });
      }
      if (type === 'date') dated.push(`${entity} ${f.from}..${f.to}`);
    }
    // equality filters (f.<field>), as the server applies them
    const eq = [...u.searchParams].filter(([k]) => k.startsWith('f.')).map(([k, v]) => [k.slice(2), v]);
    // `or` groups of eq / is_empty terms inside the filter, as the kernel applies them (G-PCB-7); the range is not
    // applied here (every row is in the test's week)
    const groups: any[] = f?.and ? f.and.filter((g: any) => g.or) : [];
    const term = (r: any, t: any) => (t.op === 'eq' ? String(r[t.field]) === String(t.value) : t.op === 'is_empty' ? r[t.field] == null : true);
    const items = (ROWS[entity] ?? []).filter((r) => eq.every(([k, v]) => String(r[k]) === v) && groups.every((g) => g.or.some((t: any) => term(r, t))));
    if (kind === 'records' && !id) return json(route, 200, { items, total: items.length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { asked, refused, dated };
}

test('B9: a calendar shows its layers, each read by its own query and turned on or off by the reader', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { asked, refused, dated } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-15`);
  // G69: the holidays' start is a date: read with YYYY-MM-DD bounds (the kernel's filter refuses an instant there)
  await expect.poll(() => dated.length, { message: 'G69 web: a date start is read with YYYY-MM-DD bounds' }).toBeGreaterThan(0);
  const cal = page.locator('[data-node="calendar"]');
  await cal.getByRole('button', { name: 'Week' }).click();
  const toggles = cal.getByRole('group', { name: 'Shown' });
  await expect(toggles.getByRole('checkbox')).toHaveCount(4);
  await expect(toggles.getByLabel('Sessions')).toBeChecked();
  await expect(toggles.getByLabel('Holidays')).toBeChecked();
  await expect(toggles.getByLabel('My notes')).not.toBeChecked();
  // the sessions at their time; the holiday on each of its days, with no time; the notes hidden at first
  await expect(cal.locator('[data-day="2027-03-16"] [data-layer="main"][data-row="s1"]')).toHaveText('17:00 Algebra');
  for (const d of ['2027-03-18', '2027-03-19']) await expect(cal.locator(`[data-day="${d}"] [data-layer="holidays"][data-row="h1"]`)).toHaveText('Spring break');
  await expect(cal.locator('[data-day="2027-03-17"] [data-layer="holidays"]')).toHaveCount(0);
  // a single-day holiday covers that day only
  await expect(cal.locator('[data-layer="holidays"][data-row="h2"]')).toHaveCount(1);
  await expect(cal.locator('[data-day="2027-03-15"] [data-layer="holidays"][data-row="h2"]')).toHaveText('Teacher day');
  // the refused source: no item, no error shown
  await expect(cal.locator('[data-layer="refused"].cal-event')).toHaveCount(0);
  await expect(cal.locator('[data-layer="notes"].cal-event')).toHaveCount(0);
  // the reader turns the notes on and the sessions off
  await toggles.getByLabel('My notes').check();
  await expect(cal.locator('[data-day="2027-03-17"] [data-layer="notes"][data-row="n1"]')).toHaveText('08:30 Dentist');
  await toggles.getByLabel('Sessions').uncheck();
  await expect(cal.locator('[data-layer="main"].cal-event')).toHaveCount(0);
  await expect(cal.locator('[data-layer="holidays"].cal-event')).toHaveCount(3);
  // each layer read with its own query, by its own start field
  expect([...new Set(asked)].sort()).toEqual(['availability valid_from', 'cohort starts_on', 'occurrence starts_at', 'period starts_on zone=B']);
  await expect(cal.locator('[role="alert"]')).toHaveCount(0);
  // the legend: each layer's swatch in its tone's colour token, its items too
  await expect(cal.locator('[data-layer="holidays"] .cal-swatch')).toHaveAttribute('data-tone', 'category.2');
  await expect(cal.locator('[data-layer="holidays"] .cal-swatch')).toHaveAttribute('style', /var\(--color-category-2\)/);
  await expect(cal.locator('.cal-event[data-layer="holidays"]').first()).toHaveAttribute('data-tone', 'category.2');
  // the holiday zone: B first, never C's; the reader picks C and the server is asked for C
  await expect(cal.locator('[data-row="h3"]')).toHaveCount(0);
  await toggles.getByLabel('Holiday zone').selectOption('C');
  await expect(cal.locator('[data-day="2027-03-16"] [data-layer="holidays"][data-row="h3"]')).toHaveText('Zone C break');
  await expect(cal.locator('[data-row="h1"]')).toHaveCount(0);
  expect(asked).toContain('period starts_on zone=C');
  // G69: the holidays' start is a date: read with date bounds (the week with its margins), never refused
  expect(refused, 'G69: no layer read with bounds its start field refuses').toEqual([]);
  expect(dated, 'G69: a date start is read with YYYY-MM-DD bounds').toContain('period 2027-03-13..2027-03-23');
  expect(errors).toEqual([]);
});

test('B9 native (G69): each layer read with bounds its start field takes, a date start with dates', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { asked, refused, dated } = await setUp(page);
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-15`);
  // the holidays layer (a date start) is read, and with YYYY-MM-DD bounds
  await expect.poll(() => dated.filter((d) => /^period \d{4}-\d{2}-\d{2}\.\.\d{4}-\d{2}-\d{2}$/.test(d)).length, { message: 'G69 native: a date start is read with YYYY-MM-DD bounds' }).toBeGreaterThan(0);
  await expect.poll(() => asked.filter((a) => a.startsWith('occurrence ')).length, { message: 'the block\'s own items are read' }).toBeGreaterThan(0);
  await expect(page.getByText('Teacher day').first()).toBeVisible();
  expect(refused, 'G69: no layer read with bounds its start field refuses').toEqual([]);
  expect(errors).toEqual([]);
});

test('G-PCB-7 native: a zone pick with or_empty keeps the holidays of no zone, read as the web block reads them', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  ROWS.period.push({ id: 'h4', name: 'National day', starts_on: '2027-03-17', ends_on: '2027-03-17', zone: null });
  try {
    const { asked } = await setUp(page, (cal) => {
      cal.props.layers = cal.props.layers.map((l: any) => (l.id === 'holidays' ? { ...l, choose: { ...l.choose, or_empty: true } } : l));
    });
    await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-15`);
    // zone B (the layer's first pick): B's holidays and the national one, never C's
    await expect(page.getByText('National day').first(), 'G-PCB-7 native: a zone pick keeps the national holiday').toBeVisible();
    await expect(page.getByText('Teacher day').first()).toBeVisible();
    await expect(page.getByText('Zone C break')).toHaveCount(0);
    // the pick goes in the filter, never as f.zone (which would drop the national holidays)
    expect(asked.filter((a) => a.startsWith('period ')).length, 'the holidays are read').toBeGreaterThan(0);
    expect(asked.filter((a) => a.includes('zone='))).toEqual([]);
    expect(errors).toEqual([]);
  } finally {
    ROWS.period.pop();
  }
});

test('G-PCB-1: the day view shows one day, and the block\'s own items take their tone from event.color_by', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await setUp(page, (cal) => {
    cal.props.views = { compact: ['agenda'], medium: ['month', 'week', 'day', 'agenda'] };
    cal.props.event = { ...cal.props.event, color_by: { field: 'status', tone_map: { planned: 'category.6' } } };
  });
  ROWS.occurrence.push({ id: 's2', title: 'Physics', starts_at: '2027-03-16T08:00:00Z', ends_at: '2027-03-16T09:00:00Z', status: 'done', time_zone: 'Europe/Paris' });
  try {
    await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-16`);
    const cal = page.locator('[data-node="calendar"]');
    await cal.getByRole('button', { name: 'Day', exact: true }).click();
    await expect(cal).toHaveAttribute('data-view', 'day');
    await expect(cal.locator('.cal-cell')).toHaveCount(1);
    await expect(cal.locator('.cal-cell')).toHaveAttribute('data-day', '2027-03-16');
    // a value the map names takes its tone; one it leaves out keeps the source's (neutral) colour
    await expect(cal.locator('[data-layer="main"][data-row="s1"]')).toHaveAttribute('data-tone', 'category.6');
    await expect(cal.locator('[data-layer="main"][data-row="s1"]')).toHaveAttribute('style', /var\(--color-category-6\)/);
    await expect(cal.locator('[data-layer="main"][data-row="s2"]')).toHaveAttribute('data-tone', 'neutral');
    // Next steps one day
    await cal.getByRole('button', { name: 'Next' }).click();
    await expect(cal.locator('.cal-cell')).toHaveAttribute('data-day', '2027-03-17');
    await expect(cal.locator('[data-layer="main"].cal-event')).toHaveCount(0);
    expect(errors).toEqual([]);
  } finally {
    ROWS.occurrence.pop();
  }
});

test('G-PCB-7: a zone pick with or_empty keeps the holidays of no zone (national ones) beside that zone\'s', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  ROWS.period.push({ id: 'h4', name: 'National day', starts_on: '2027-03-17', ends_on: '2027-03-17', zone: null });
  try {
    const { asked } = await setUp(page, (cal) => {
      cal.props.layers = cal.props.layers.map((l: any) => (l.id === 'holidays' ? { ...l, choose: { ...l.choose, or_empty: true } } : l));
    });
    await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-15`);
    const cal = page.locator('[data-node="calendar"]');
    await cal.getByRole('button', { name: 'Week' }).click();
    // zone B first: B's holidays and the national one, never C's
    await expect(cal.locator('[data-day="2027-03-17"] [data-layer="holidays"][data-row="h4"]'), 'G-PCB-7 web: a zone pick keeps the national holiday').toHaveText('National day');
    await expect(cal.locator('[data-layer="holidays"][data-row="h1"]').first()).toBeVisible();
    await expect(cal.locator('[data-row="h3"]')).toHaveCount(0);
    // C: C's and the national one
    await cal.getByRole('group', { name: 'Shown' }).getByLabel('Holiday zone').selectOption('C');
    await expect(cal.locator('[data-day="2027-03-16"] [data-layer="holidays"][data-row="h3"]')).toHaveText('Zone C break');
    await expect(cal.locator('[data-layer="holidays"][data-row="h4"]')).toHaveCount(1);
    await expect(cal.locator('[data-row="h1"]')).toHaveCount(0);
    // the pick goes in the filter, never as f.zone (which would drop the national holidays)
    expect(asked.filter((a) => a.includes('zone='))).toEqual([]);
    // All: every zone
    await cal.getByRole('group', { name: 'Shown' }).getByLabel('Holiday zone').selectOption('');
    await expect(cal.locator('[data-layer="holidays"][data-row="h1"]').first()).toBeVisible();
    await expect(cal.locator('[data-layer="holidays"][data-row="h3"]')).toHaveCount(1);
    expect(errors).toEqual([]);
  } finally {
    ROWS.period.pop();
  }
});
