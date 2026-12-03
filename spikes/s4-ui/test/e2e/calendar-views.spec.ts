// Calendar views (lane KV) in the browser: the records calendar's toolbar switches month, week, day and agenda; the
// day view shows the one day with its items in time order and steps a day at a time; where a day view is offered a
// month or week cell's date opens that day; `view` picks the view it opens on. Without `day` in `views` and without
// `view` it opens and draws as before. `view` and the extra view go into the compiled document, as a server with
// the schema line sends them.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

test.use({ timezoneId: 'Europe/Paris', locale: 'en-GB', viewport: { width: 1400, height: 900 } });

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 's2', title: 'Geometry', starts_at: '2027-03-16T15:00:00Z', ends_at: '2027-03-16T16:00:00Z', status: 'planned', time_zone: 'Europe/Paris' },
  { id: 's1', title: 'Algebra', starts_at: '2027-03-16T08:00:00Z', ends_at: '2027-03-16T09:00:00Z', status: 'planned', time_zone: 'Europe/Paris' },
  { id: 's3', title: 'Reading', starts_at: '2027-03-17T09:00:00Z', ends_at: '2027-03-17T10:00:00Z', status: 'planned', time_zone: 'Europe/Paris' },
];

async function setUp(page: Page, props: Record<string, unknown> | null) {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (props && n.type === 'block' && n.block === 'calendar@1') n.props = { ...n.props, ...props };
      Object.values(n).forEach(visit);
    };
    visit(doc.root);
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const windows: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'occurrence' && !id) {
      const f = JSON.parse(u.searchParams.get('filter') ?? '{}');
      windows.push(`${f.from}..${f.to}`);
      return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.calendar?day=2027-03-16`);
  return { cal: page.locator('[data-node="calendar"]'), errors, windows };
}

test('the toolbar switches month, week, day and agenda; view picks the first one shown', async ({ page }) => {
  const { cal, errors } = await setUp(page, { views: ['month', 'week', 'day', 'agenda'], view: 'week' });
  const bar = cal.getByRole('group', { name: 'View' });
  await expect(bar.getByRole('button')).toHaveText(['Month', 'Week', 'Day', 'Agenda']);
  await expect(bar.getByRole('button', { name: 'Week' })).toHaveAttribute('aria-pressed', 'true');
  await expect(cal).toHaveAttribute('data-view', 'week');
  await expect(cal.locator('.cal-cell')).toHaveCount(7);
  for (const [v, cells] of [['Month', 42], ['Day', 1], ['Week', 7]] as const) {
    await bar.getByRole('button', { name: v }).click();
    await expect(cal.locator('.cal-cell')).toHaveCount(cells);
  }
  await bar.getByRole('button', { name: 'Agenda' }).click();
  await expect(cal.locator('.cal-agenda-list .cal-day')).toHaveCount(2);
  expect(errors).toEqual([]);
});

test('the day view: one day, its items in time order, a day at a time, its full date as the title', async ({ page }) => {
  const { cal, errors, windows } = await setUp(page, { views: ['day', 'week'] });
  await expect(cal).toHaveAttribute('data-view', 'day');
  await expect(cal.locator('.cal-title')).toHaveText('Tuesday, March 16, 2027');
  const day = cal.locator('.cal-cell[data-day="2027-03-16"]');
  await expect(day.locator('.cal-event')).toHaveText(['09:00 Algebra', '16:00 Geometry']);
  await expect(cal.locator('.cal-cell')).toHaveCount(1);
  await cal.getByRole('button', { name: 'Next' }).click();
  await expect(cal.locator('.cal-cell[data-day="2027-03-17"] .cal-event')).toHaveText(['10:00 Reading']);
  await cal.getByRole('button', { name: 'Next' }).click();
  await expect(cal.locator('.cal-cell[data-day="2027-03-18"] .cal-event')).toHaveCount(0);
  await expect(cal.getByText('No items in this range.')).toBeVisible();
  await cal.getByRole('button', { name: 'Previous' }).click();
  await cal.getByRole('button', { name: 'Previous' }).click();
  await expect(cal.locator('.cal-title')).toHaveText('Tuesday, March 16, 2027');
  // the read covers the day (with the zone margins of every view)
  expect(windows.some((w) => w.startsWith('2027-03-15') || w.includes('2027-03-15T'))).toBe(true);
  expect(errors).toEqual([]);
});

test('where a day view is offered, a month or week cell date opens that day', async ({ page }) => {
  const { cal, errors } = await setUp(page, { views: ['month', 'day'] });
  await cal.getByRole('button', { name: /Show .*17/ }).click();
  await expect(cal).toHaveAttribute('data-view', 'day');
  await expect(cal.getByRole('group', { name: 'View' }).getByRole('button', { name: 'Day' })).toHaveAttribute('aria-pressed', 'true');
  await expect(cal.locator('.cal-cell[data-day="2027-03-17"] .cal-event')).toHaveText(['10:00 Reading']);
  expect(errors).toEqual([]);
});

test('without day and without view the calendar opens and draws as before', async ({ page }) => {
  const { cal, errors } = await setUp(page, null);
  await expect(cal).toHaveAttribute('data-view', 'month');
  await expect(cal.getByRole('group', { name: 'View' }).getByRole('button')).toHaveText(['Month', 'Week', 'Agenda']);
  await expect(cal.locator('.cal-open-day')).toHaveCount(0);
  await expect(cal.locator('.cal-cell')).toHaveCount(42);
  expect(errors).toEqual([]);
});
