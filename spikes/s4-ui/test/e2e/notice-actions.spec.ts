// G-PCA-10: a notice's actions are drawn after its text, on web and native, as page-header draws its own: the
// dashboards' "see the charts" under their notice was compiled into the document and then dropped by the renderer.
// A notice with one route action is added to oakridge's learners page; the action shows and opens its page.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const LABEL = 'See the charts';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const NOTICE = { type: 'block', id: 'charts_notice', block: 'notice@1', props: { label: 'Charts moved to their own page', tone: 'info' }, actions: [{ route: 'page.reports', label: LABEL }] };

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.learners'].layout.children.unshift(structuredClone(NOTICE));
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
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCA-10 ${name}: a notice draws its action, which opens its page`, async ({ page }) => {
    await open(page, base);
    const notice = page.getByRole('status').filter({ hasText: 'Charts moved to their own page' });
    await expect(notice).toBeVisible();
    const action = notice.getByText(LABEL, { exact: true });
    await expect(action, `G-PCA-10 ${name}: NOTICE ACTION drawn`).toBeVisible();
    await action.click();
    await expect.poll(() => page.url(), { message: `G-PCA-10 ${name}: the action opens its page` }).toContain('page.reports');
  });
