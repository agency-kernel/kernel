// G-PCC-PW5 in the browser, the toolbar: with `toolbar: compact` a records list folds its filters behind a Filters
// button that names how many are set, and draws export and the view switch as named icon buttons; native folds the
// filters the same way. The learners page with two filters and the view switch; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = Array.from({ length: 60 }, (_, i) => ({ id: `l-${i + 1}`, last_name: `Learner ${String(i + 1).padStart(2, '0')}`, first_name: 'Sam', level: 'middle', mode: 'remote', status: 'active', _can: {} }));

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') Object.assign(n.props, { page_size: 5, pager: 'numbered', toolbar: 'compact', view_toggle: true, filters: [{ field: 'level' }, { field: 'mode' }], collapse: undefined });
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      const offset = Number(u.searchParams.get('offset') ?? 0);
      const limit = Number(u.searchParams.get('limit') ?? 25);
      return json(route, 200, { items: ROWS.slice(offset, offset + limit), total: ROWS.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

test('G-PCC-PW5 web: a compact toolbar folds the filters behind a button with their count; export and view are icons', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, WEB);
  const bar = page.locator('[data-node="list"] [role="toolbar"]');
  const toggle = bar.getByRole('button', { name: 'Filters', exact: true });
  await expect(toggle, 'G-PCC-PW5 web: FILTERS FOLDED').toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('[data-node="list"] select'), 'G-PCC-PW5 web: NO FILTER DRAWN WHILE FOLDED').toHaveCount(0);
  // the fold is drawn only when open, so the button names it only then (#175 NIT 1)
  await expect(toggle, 'G-PCC-PW5 web: NO CONTROLS WHILE FOLDED').not.toHaveAttribute('aria-controls');
  await toggle.click();
  const fold = page.getByRole('group', { name: 'Filters' });
  await expect(toggle, 'G-PCC-PW5 web: THE BUTTON CONTROLS THE FOLD').toHaveAttribute('aria-controls', (await fold.getAttribute('id'))!);
  await expect(fold.locator('select'), 'G-PCC-PW5 web: THE FOLD HOLDS THE FILTERS').toHaveCount(2);
  await fold.locator('select').first().selectOption({ index: 1 });
  const named = bar.getByRole('button', { name: 'Filters, 1 set' });
  await expect(named, 'G-PCC-PW5 web: THE BUTTON NAMES HOW MANY ARE SET').toHaveAttribute('aria-expanded', 'true');
  await expect(named.locator('.count')).toHaveText('1');
  // export and the view switch as named icon buttons
  await expect(bar.getByRole('button', { name: 'Export CSV' }).locator('svg'), 'G-PCC-PW5 web: EXPORT IS AN ICON').toHaveCount(1);
  const view = bar.getByRole('group', { name: 'View' });
  await expect(view.getByRole('button').locator('svg'), 'G-PCC-PW5 web: VIEW SWITCH ICONS').toHaveCount(2);
  await view.getByRole('button').nth(1).click();
  await expect(page.locator('[data-node="list"] li.card').first()).toBeVisible();
});

test('G-PCC-PW5 native: a compact toolbar folds the filters behind a button with their count', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await open(page, NATIVE);
  const toggle = page.getByRole('button', { name: 'Filters', exact: true });
  await expect(toggle, 'G-PCC-PW5 native: FILTERS FOLDED').toHaveAttribute('aria-expanded', 'false');
  await expect(toggle, 'a fold button is not a pressed toggle').not.toHaveAttribute('aria-pressed');
  await expect(page.getByRole('radio', { name: 'All' }), 'G-PCC-PW5 native: NO FILTER DRAWN WHILE FOLDED').toHaveCount(0);
  await toggle.click();
  await expect(page.getByRole('radio', { name: 'All' }), 'G-PCC-PW5 native: THE FOLD HOLDS THE FILTERS').toHaveCount(2);
  await page.getByRole('radiogroup').first().getByRole('radio').nth(1).click();
  await expect(page.getByRole('button', { name: 'Filters, 1 set' }), 'G-PCC-PW5 native: THE BUTTON NAMES HOW MANY ARE SET').toBeVisible();
  await expect(page.getByRole('button', { name: 'Filters, 1 set' }), 'G-PCC-PW5 native: OPEN FOLD EXPANDED').toHaveAttribute('aria-expanded', 'true');
});
