// G-PCC-PW7 in the browser: a long unbroken value (a video URL) in a records table wraps inside its cell at 1280 px, so
// the row actions stay inside the table frame and the table does not scroll sideways; at 1024 px short values (a level,
// a first name, a status) stay whole on one line: only a cell with a long unbroken run may break inside a word. The
// learners page with five row actions, one inline; the records API is mocked.
import { test, expect, type Locator, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const LONG = `https://video.example.test/watch/${'a1b2c3d4'.repeat(30)}`;
const URL_ROWS = [{ id: 'a', last_name: 'Doe', first_name: LONG, level: 'middle', mode: 'remote', status: 'active', _can: { archive: true, reactivate: true } }];

async function setUp(page: Page, rows: unknown[]) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      const [archive, reactivate, assign] = n.props.row_actions;
      n.props.row_actions = [reactivate, archive, assign, { ...reactivate, label: 'Reactivate again' }, { ...reactivate, label: 'Reactivate once more' }];
      n.props.row_actions_inline = 1;
      n.props.collapse = undefined;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: rows, total: rows.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

test('G-PCC-PW7 web: a long unbroken value wraps in its cell and the actions stay inside the table frame at 1280 px', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await setUp(page, URL_ROWS);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const wrap = page.locator('[data-node="list"] .tbl-wrap');
  const row = wrap.locator('table tbody tr').first();
  await expect(row.getByText(LONG)).toBeVisible();
  const frame = (await wrap.boundingBox())!;
  const actions = (await row.locator('td:has(> .row-actions)').boundingBox())!;
  expect(actions.x + actions.width, 'G-PCC-PW7 web: ACTIONS INSIDE THE FRAME').toBeLessThanOrEqual(frame.x + frame.width + 1);
  const scroll = await wrap.evaluate((el) => el.scrollWidth - el.clientWidth);
  expect(scroll, 'G-PCC-PW7 web: NO SIDEWAYS SCROLL').toBeLessThanOrEqual(1);
});

/** The line boxes a cell's text takes. */
const lines = (cell: Locator) =>
  cell.evaluate((el) => {
    const r = document.createRange();
    r.selectNodeContents(el);
    return new Set([...r.getClientRects()].filter((x) => x.width > 0).map((x) => Math.round(x.top))).size;
  });

test('G-PCC-PW7 web: at 1024 px short values stay whole on one line', async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 800 });
  await setUp(page, [{ ...URL_ROWS[0], last_name: 'Montgomery-Fitzwilliam', first_name: 'Alexandrina' }]);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const row = page.locator('[data-node="list"] table tbody tr').first();
  await expect(row.getByText('Alexandrina')).toBeVisible();
  for (const word of ['Alexandrina', 'Middle', 'Remote', 'Active']) {
    const cell = row.getByRole('cell').filter({ hasText: new RegExp(`^${word}$`, 'i') }).first();
    expect(await lines(cell), `G-PCC-PW7 web: ${word.toUpperCase()} ON ONE LINE`).toBe(1);
  }
  await expect(row.locator('td.cell-break'), 'G-PCC-PW7 web: NO SHORT CELL MAY BREAK').toHaveCount(0);
});
