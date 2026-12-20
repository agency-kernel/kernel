// G-PCB-16 in the browser: a table row's route action (an "eye" that opens the row's drawer) beside its commands. On web
// it is an icon-only link named by its label, coloured by its tone like a command's icon button (G-THEME-16); on
// native a link named by its label (native draws no icons yet). Following it opens the row's record in its drawer.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { signIn } from '../sign-in';
import { toneCssVar, toneOf } from '@s4/runtime';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ROWS = [
  { id: 'a', last_name: 'Doe', first_name: 'Jo', level: 'middle', mode: 'remote', status: 'active', email: 'jo@example.test' },
  { id: 'b', last_name: 'Roe', first_name: 'Sam', level: 'primary', mode: 'remote', status: 'active', email: 'sam@example.test' },
];

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      n.props.collapse = undefined;
      n.props.row_actions = [{ route: 'page.learners', args: { id: 'row.id' }, label: 'View', icon: 'eye', tone: 'primary' }, ...(n.props.row_actions ?? [])];
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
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
    if (kind === 'records' && entity === 'learner' && !id) return json(route, 200, { items: ROWS.map((r) => ({ ...r, can: {} })), total: ROWS.length, can: {} });
    if (kind === 'records' && entity === 'learner' && id) return json(route, 200, { ...ROWS.find((r) => r.id === id), can: {} });
    if (kind === 'records' && !id) return json(route, 200, { items: [], total: 0, can: {} });
    return json(route, 404, { code: 'record.not_found' });
  });
  await signIn(page, 't');
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

test('G-PCB-16 web: a row route action is an icon-only link named by its label, toned, that opens the row', async ({ page }) => {
  await open(page, WEB);
  const row = page.locator('[data-node="list"] tbody tr').filter({ hasText: 'Roe' });
  const view = row.getByRole('link', { name: 'View', exact: true });
  await expect(view, 'G-PCB-16 web: THE ROW HAS ITS VIEW LINK').toBeVisible({ timeout: 10_000 });
  await expect(view.locator('svg.icon[data-icon="eye"]'), 'G-PCB-16 web: THE LINK DRAWS ITS ICON').toHaveCount(1);
  await expect(view).not.toContainText('View');
  const tone = await page.evaluate((css) => {
    const app = document.querySelector('.app') as HTMLElement;
    const d = document.createElement('div');
    d.style.color = css;
    app.appendChild(d);
    const want = getComputedStyle(d).color;
    d.remove();
    const a = document.querySelector('[data-node="list"] tbody tr a[aria-label="View"]') as HTMLElement;
    return { want, got: getComputedStyle(a).color };
  }, toneCssVar(toneOf('primary')));
  expect(tone.got, 'G-PCB-16 web: THE LINK TAKES ITS TONE').toBe(tone.want);
  await view.click();
  await expect(page).toHaveURL(/page\.learners\?id=b/);
  await expect(page.getByRole('dialog', { name: 'Learner' })).toContainText('Roe');
});

test('G-PCB-16 native: a row route action is a link named by its label that opens the row', async ({ page }) => {
  await open(page, NATIVE);
  const view = page.getByRole('link', { name: 'View', exact: true }).nth(1);
  await expect(view, 'G-PCB-16 native: THE ROW HAS ITS VIEW LINK').toBeVisible({ timeout: 10_000 });
  await view.click();
  await expect(page.getByText('Roe').first()).toBeVisible();
  await expect.poll(() => page.evaluate(() => location.hash)).toContain('id=b');
});
