// B9: calendar layers. Besides its own items (sessions), a calendar shows further sources (holidays, personal notes),
// each read with its own query, coloured by a tone of the registry (a legend), shown or hidden by the reader, and
// filtered by a value the reader picks where the layer offers one (a holiday layer's zone). A layer given as dates only (a holiday) has no time
// and covers each of its days. The `layers` prop joins the calendar's schema after the schema split (F0-a): until
// then this test adds it to the compiled document, as the compiler will send it.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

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

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries['q.holidays'] = { entity: 'period', kind: 'list', fields: ['id', 'name', 'starts_on', 'ends_on', 'zone'] };
  files.tenant.queries['q.notes'] = { entity: 'availability', kind: 'list', fields: ['id', 'note', 'valid_from'] };
  files.tenant.queries['q.refused'] = { entity: 'cohort', kind: 'list', fields: ['id', 'name', 'starts_on'] };
  for (const r of ['coordinator']) files.cedar.roles[r].queries.push('q.holidays', 'q.notes', 'q.refused');
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    // the layers, as the compiler will send them once the calendar's schema has them
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'block' && n.block === 'calendar@1') n.props = { ...n.props, layer_label: 'Sessions', layers: LAYERS };
      Object.values(n).forEach(visit);
    };
    visit(doc.root);
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const asked: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && !id) asked.push(`${entity} ${JSON.parse(u.searchParams.get('filter') ?? '{}').field}${u.searchParams.get('f.zone') ? ` zone=${u.searchParams.get('f.zone')}` : ''}`);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'cohort' && !id) return json(route, 403, { code: 'access.forbidden' });
    // equality filters (f.<field>), as the server applies them
    const eq = [...u.searchParams].filter(([k]) => k.startsWith('f.')).map(([k, v]) => [k.slice(2), v]);
    const items = (ROWS[entity] ?? []).filter((r) => eq.every(([k, v]) => String(r[k]) === v));
    if (kind === 'records' && !id) return json(route, 200, { items, total: items.length, can: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  return { asked };
}

test('B9: a calendar shows its layers, each read by its own query and turned on or off by the reader', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const { asked } = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-15`);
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
  expect(errors).toEqual([]);
});
