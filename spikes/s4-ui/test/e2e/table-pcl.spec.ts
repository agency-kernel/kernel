// A list's looks from the walkthrough, in the browser (the native door and the contract: test/unit/table-pcl.test.ts):
// - G-PCL-3: a row action with `when_unavailable: hide` is left out of a row whose flag refuses it, in the table and
//   on the cards; one without it stays, disabled with its reason (the default).
// - G-PCL-4: an empty list draws the page's own icon and title above its line.
// - G-PCL-6: a pill column's `icon_map` draws a value it names as an outlined pill with that icon, in the value's tone.
// - G-PCA-20: a card's badge takes the icon map of the column showing its field, as the table cell does.
// Documents are compiled here (so the compiler carries the new props) and served with page.route, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'a', last_name: 'Doe', first_name: 'Jo', level: 'middle', mode: 'remote', status: 'active', _can: { archive: true, reactivate: true } },
  { id: 'b', last_name: 'Roe', first_name: 'Sam', level: 'primary', mode: 'remote', status: 'archived', _can: { archive: false, reactivate: false } },
];

async function setUp(page: Page, opts: { rows: typeof ROWS; empty?: unknown; card?: unknown }) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any): void => {
    if (Array.isArray(n)) return n.forEach(visit);
    if (!n || typeof n !== 'object') return;
    if (n.id === 'list') {
      n.props.row_actions[0] = { ...n.props.row_actions[0], when_unavailable: 'hide' };
      n.props.columns = n.props.columns.map((c: any) => (c.field === 'status' ? { ...c, format: 'pill', tone_map: { active: 'success' }, icon_map: { active: 'check' } } : c));
      if (opts.empty) n.props.empty = opts.empty;
      if (opts.card) n.props.card = opts.card;
      return;
    }
    Object.values(n).forEach(visit);
  };
  visit(files.pages['page.learners']);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: opts.rows, total: opts.rows.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

async function open(page: Page) {
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

for (const [name, width] of [['table', 1400], ['cards', 390]] as const)
  test(`G-PCL-3 web (${name}): a hiding action leaves the row that refuses it; a default one stays disabled`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page, { rows: ROWS });
    await open(page);
    const a = page.locator('[data-node="list"] [data-row="a"]');
    const b = page.locator('[data-node="list"] [data-row="b"]');
    await expect(a.locator('[data-command="learner.archive"]'), 'the row that may archive offers it').toHaveCount(1, { timeout: 10_000 });
    await expect(b.locator('[data-command="learner.archive"]'), 'G-PCL-3 WEB HIDES THE REFUSED ACTION').toHaveCount(0);
    await expect(b.locator('[data-command="learner.reactivate"]'), 'a default action stays, disabled').toHaveAttribute('aria-disabled', 'true');
  });

test('G-PCL-4 web: an empty list draws its own icon and title above its line', async ({ page }) => {
  await setUp(page, { rows: [], empty: { label: 'Learners you add appear here', title: 'No learners yet', icon: 'users' } });
  await open(page);
  const state = page.locator('[data-node="list"] [data-empty-state]');
  await expect(state.locator('[data-empty-title]'), 'G-PCL-4 WEB EMPTY TITLE').toHaveText('No learners yet', { timeout: 10_000 });
  await expect(state.locator('svg.icon[data-icon="users"]'), 'G-PCL-4 WEB EMPTY ICON').toHaveCount(1);
  await expect(state.locator('[data-empty]')).toHaveText('Learners you add appear here');
});

test('G-PCL-6 web: a pill value the icon map names is an outlined pill with its icon, in its tone', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, { rows: ROWS });
  await open(page);
  const pill = page.locator('[data-node="list"] [data-row="a"] .badge.pill');
  await expect(pill, 'G-PCL-6 WEB OUTLINED PILL').toHaveClass(/outlined/, { timeout: 10_000 });
  await expect(pill.locator('svg.icon[data-icon="check"]')).toHaveCount(1);
  const look = await pill.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { color: cs.color, border: cs.borderTopColor, bg: cs.backgroundColor };
  });
  expect(look.border, 'the border in the value tone').toBe(look.color);
  expect(look.bg, 'no fill').toBe('rgba(0, 0, 0, 0)');
  const plain = page.locator('[data-node="list"] [data-row="b"] .badge.pill');
  await expect(plain, 'a value the map lacks keeps the plain pill').not.toHaveClass(/outlined/);
  await expect(plain.locator('svg.icon')).toHaveCount(0);
});

test('G-PCA-20 web: a card badge takes its column icon map, as the table cell does', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 900 });
  await setUp(page, { rows: ROWS, card: { title: 'last_name', badge: 'status' } });
  await open(page);
  const pill = page.locator('[data-node="list"] .card[data-row="a"] .badge.pill');
  await expect(pill, 'G-PCA-20 WEB CARD BADGE OUTLINED').toHaveClass(/outlined/, { timeout: 10_000 });
  await expect(pill.locator('svg.icon[data-icon="check"]'), 'G-PCA-20 WEB CARD BADGE ICON').toHaveCount(1);
  const plain = page.locator('[data-node="list"] .card[data-row="b"] .badge.pill');
  await expect(plain, 'a value the map lacks keeps the plain pill').not.toHaveClass(/outlined/);
  await expect(plain.locator('svg.icon')).toHaveCount(0);
});
