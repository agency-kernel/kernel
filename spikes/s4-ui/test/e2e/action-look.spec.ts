// A row action's look in the browser (G-THEME-16): an action with an icon is an icon-only button named by its label,
// square at iconButton.size; its tone colours the icon and the border, and an untoned one takes iconButton.*. The
// document and native sides are unit-tested (test/unit/action-look.test.ts).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { signIn } from '../sign-in';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'a', last_name: 'Doe', first_name: 'Jo', level: 'middle', mode: 'remote', status: 'active', email: 'jo@example.test' },
  { id: 'b', last_name: 'Roe', first_name: 'Sam', level: 'primary', mode: 'remote', status: 'active', email: 'sam@example.test' },
];

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      n.props.collapse = undefined;
      n.props.row_actions[0] = { ...n.props.row_actions[0], icon: 'trash', tone: 'danger' };
      n.props.row_actions[1] = { ...n.props.row_actions[1], icon: 'check' };
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle, errors } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/en/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const routeId = parts.pop()!;
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: routeId }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', async (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      return json(route, 200, meta(entity));
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS.map((r) => ({ ...r, can: { 'learner.archive': true, 'learner.reactivate': true } })), total: ROWS.length, can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  return { errors };
}

async function open(page: Page, base: string) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && !/Failed to load resource/.test(m.text()) && errors.push(m.text()));
  await signIn(page, 't');
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  return errors;
}


test('web: an icon action is a square icon-only button named by its label, coloured by its tone or iconButton.*', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const s = await setUp(page);
  expect(s.errors).toEqual([]);
  const errors = await open(page, WEB);
  const row = page.locator('[data-node="list"] tbody tr').first();
  const archive = row.locator('button[data-command="learner.archive"]');
  const reactivate = row.locator('button[data-command="learner.reactivate"]');
  await expect(archive).toBeVisible({ timeout: 10_000 });
  await expect(archive).toHaveAccessibleName('Archive');
  await expect(archive.locator('svg.icon[data-icon="trash"]')).toHaveCount(1);
  await expect(archive).not.toContainText('Archive');
  await expect(reactivate.locator('svg.icon[data-icon="check"]')).toHaveCount(1);
  // the tokens as the page resolved them, read inside the app root where the theme variables are defined
  const look = await page.evaluate(() => {
    const app = document.querySelector('.app') as HTMLElement;
    const probe = (css: string) => {
      const d = document.createElement('div');
      d.style.cssText = css;
      app.appendChild(d);
      const cs = getComputedStyle(d);
      const out = { color: cs.color, border: cs.borderTopColor, bg: cs.backgroundColor, w: cs.width };
      d.remove();
      return out;
    };
    const btn = (c: string) => {
      const cs = getComputedStyle(document.querySelector(`[data-node="list"] tbody tr button[data-command="${c}"]`)!);
      return { color: cs.color, border: cs.borderTopColor, bg: cs.backgroundColor, w: cs.width, h: cs.height };
    };
    return {
      danger: probe('color: var(--color-status-danger)').color,
      icon: probe('color: var(--iconButton-icon)').color,
      border: probe('border: 1px solid var(--iconButton-border)').border,
      bg: probe('background: var(--iconButton-background)').bg,
      size: probe('width: var(--iconButton-size)').w,
      archive: btn('learner.archive'),
      reactivate: btn('learner.reactivate'),
    };
  });
  expect(look.archive.color).toBe(look.danger);
  expect(look.archive.border).toBe(look.danger);
  expect(look.archive.bg).toBe(look.bg);
  expect(look.reactivate.color).toBe(look.icon);
  expect(look.reactivate.border).toBe(look.border);
  expect(look.reactivate.color).not.toBe(look.danger);
  expect(look.archive.w).toBe(look.size);
  expect(look.archive.h).toBe(look.size);
  // an action without an icon keeps its text button
  await expect(row.locator('button[data-command="learner.assign_group"]')).toHaveText('Assign to a group');
  expect(errors).toEqual([]);
});
