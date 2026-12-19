// G47: a ranked list shows each row's position. oakridge's learners table gains `rank: { by: level }`; the records
// API is mocked. Rows on page 1 take 1.., ties on the ranked field share a rank, the first three are the podium, page
// 2 goes on from the offset, and the phone cards show the same position before their title.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const LEVELS = ['high', 'middle', 'middle', 'low', 'low', 'low', 'low', 'low', 'low', 'low', 'none', 'none'];
const ROWS = LEVELS.map((level, i) => ({ id: `00000000-0000-4000-8000-0000000000${String(i + 10)}`, first_name: `F${i}`, last_name: `Learner ${i}`, level, mode: 'in_person', status: 'active' }));

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const list = files.pages['page.learners'].layout.children.find((n: any) => n.id === 'list');
  list.props.rank = { by: 'level' };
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
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) {
      const off = Number(u.searchParams.get('offset') ?? 0);
      const lim = Number(u.searchParams.get('limit') ?? 10);
      return json(route, 200, { items: ROWS.slice(off, off + lim), total: ROWS.length, can: {} });
    }
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

const ranksIn = (page: Page) => page.locator('[data-node="list"] tbody .rank').allTextContents();

test('web: a ranked table numbers its rows from the offset, ties sharing a rank, the first three on the podium', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const table = page.locator('[data-node="list"]');
  await expect(table.getByRole('columnheader', { name: 'Rank' })).toBeVisible();
  await expect.poll(() => ranksIn(page), { message: 'G47: ties share a rank' }).toEqual(['#1', '#2', '#2', '#4', '#4', '#4', '#4', '#4', '#4', '#4']);
  await expect(table.locator('tbody .rank[data-podium]')).toHaveCount(3);
  await expect(table.locator('tbody tr').nth(3).locator('.rank')).not.toHaveAttribute('data-podium');
  // page 2 goes on from the offset
  await table.getByRole('button', { name: /next/i }).click();
  await expect.poll(() => ranksIn(page), { message: 'G47: the second page goes on from the offset' }).toEqual(['#11', '#11']);
});

test('web: a phone card shows its position before its title', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await setUp(page);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const cards = page.locator('[data-node="list"] .card');
  await expect(cards.first().locator('.card-title .rank')).toHaveText('#1');
  await expect(cards.nth(2).locator('.card-title .rank')).toHaveText('#2');
});

test('native: a ranked table numbers its rows as the web does', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page);
  await signIn(page, 't');
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  await expect(page.getByRole('columnheader', { name: 'Rank' })).toBeVisible();
  const rows = page.getByRole('row').filter({ hasText: 'Learner' });
  await expect(rows.first(), 'G47 native: the first row is ranked 1').toContainText('#1');
  await expect(rows.nth(2), 'G47 native: ties share a rank').toContainText('#2');
  await expect(rows.nth(3)).toContainText('#4');
});
