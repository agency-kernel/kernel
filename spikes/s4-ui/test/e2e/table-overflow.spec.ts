// G77 in the browser: a records table with more row actions than `row_actions_inline` shows that many inline and the
// rest in the row's "More actions" menu; a menu action that asks first (a confirmation) keeps its dialog open until
// answered. The learners page is compiled here with five row actions, one inline; the records API is mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [{ id: 'a', last_name: 'Doe', first_name: 'Jo', level: 'middle', mode: 'remote', status: 'active', _can: { archive: true, reactivate: true } }];

async function setUp(page: Page) {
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
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS, total: ROWS.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
}

test('web: row actions beyond row_actions_inline go into the row\'s overflow menu', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page);
  await signIn(page, 't');
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const row = page.locator('[data-node="list"] table tbody tr').first();
  const more = row.getByRole('button', { name: 'More actions' });
  await expect(more, 'G77: one menu button per row').toHaveAttribute('aria-haspopup', 'menu');
  await expect(row.locator('.row-actions > [data-command]'), 'G77: one action inline').toHaveCount(1);
  await expect(row.getByRole('menu')).toHaveCount(0);
  await more.click();
  const menu = row.getByRole('menu', { name: 'More actions' });
  await expect(menu.locator('[data-command]'), 'G77: the other four in the menu').toHaveCount(4);
  await expect(menu.locator('[data-command]').first()).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(row.getByRole('menu')).toHaveCount(0);
  await expect(more).toBeFocused();
  // the archive action asks first: its dialog stays open inside the menu until answered
  await more.click();
  await menu.locator('[data-command="learner.archive"]').click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog, 'G77: a confirmation from the menu stays open').toBeVisible();
  await page.keyboard.press('Tab');
  await expect(dialog, 'G77: Tab inside the dialog does not close it').toBeVisible();
});
