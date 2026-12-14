// G-UX-2: an action declared with `confirm` asks in the app's own themed dialog, never the browser's box. Cancel (or
// Escape) sends nothing; the dialog's confirm button runs the command once. Documents are compiled here and served
// with page.route; the records API is mocked and every command post is recorded.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROW = { id: 'l1', last_name: 'Martin', first_name: 'Ana', level: 'b1', status: 'active', _can: { archive: true } };

async function setUp(page: Page, locale = 'en') {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale, route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: string[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    if (req.method() === 'POST') {
      posts.push(path);
      return json(route, 200, { ...ROW, status: 'archived', _can: {} });
    }
    const [, kind, entity, id] = path.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 1, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: [ROW], total: 1, can: { create: true } });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  // the browser's own confirm box must never open
  const native: string[] = [];
  page.on('dialog', (d) => (native.push(d.message()), d.dismiss()));
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=${locale}#/page.learners`);
  return { posts, native, row: page.locator('[data-node="list"] tr[data-row="l1"]') };
}

test('a confirmed action asks in the app dialog; cancel and Escape send nothing', async ({ page }) => {
  const { posts, native, row } = await setUp(page);
  await row.getByRole('button', { name: 'Archive' }).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask, 'the in-app dialog asks the pack question').toContainText('Archive this learner?');
  await expect(ask.getByRole('button', { name: 'Cancel' }), 'cancel has the focus').toBeFocused();
  await expect(ask.getByRole('button', { name: 'Archive' }), 'a danger action confirms in red').toHaveClass(/danger/);
  await ask.getByRole('button', { name: 'Cancel' }).click();
  await expect(ask).toHaveCount(0);
  await row.getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByRole('alertdialog')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('alertdialog'), 'Escape cancels').toHaveCount(0);
  expect(posts, 'nothing is sent without a yes').toEqual([]);
  expect(native, "the browser's box never opens").toEqual([]);
});

test("the dialog's confirm button runs the command once", async ({ page }) => {
  const { posts, native, row } = await setUp(page);
  await row.getByRole('button', { name: 'Archive' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Archive' }).click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect.poll(() => posts.length, 'one command post').toBe(1);
  expect(posts[0]).toContain('l1');
  expect(native).toEqual([]);
});

test('in French, the dialog cancels with the French text', async ({ page }) => {
  const { row } = await setUp(page, 'fr');
  await row.locator('button[data-command="learner.archive"]').click();
  await expect(page.getByRole('alertdialog').locator('[data-confirm="no"]')).toHaveText('Annuler');
});
