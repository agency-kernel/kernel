// G40 in the browser, web and native: `page-header@1` greets the signed-in person by first name, read from their own
// record (`self=true`) through `title_from`; the fallback title shows while that read is on its way, and stays when it
// is refused (never a raw `{name}` or "Hello, !").
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const QUERY = 'q.individual.me';
const ME = { id: 'p1', first_name: 'Tia', last_name: 'Ess', version: 4, _can: {} };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, base: string, answer: (route: Route) => Promise<unknown>) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[QUERY] = { entity: 'individual', fields: ['id', 'first_name', 'last_name'], args: { self: 'true', limit: '1' } };
  const r = files.cedar.roles.coordinator;
  r.queries = [...new Set([...r.queries, QUERY])];
  files.pages['page.learners'].layout.children.unshift({
    type: 'block',
    id: 'hello',
    block: 'page-header@1',
    props: { title: 'Hello, {name}', title_fallback: 'Hello', title_from: { query: QUERY, params: { name: 'first_name' } } },
  });
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const selfReads: string[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'individual' && !id && u.searchParams.get('self') === 'true') {
      selfReads.push(u.search);
      return answer(route);
    }
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=en#/page.learners`);
  return { selfReads };
}

// the header opens the page, so it is the page's level-1 heading (G-PCC-PW9)
const heading = (page: Page, name: string) => page.getByRole('heading', { level: 1, name, exact: true });

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`G40 ${name}: the page header greets the person by first name, the fallback first`, async ({ page }) => {
    let release!: () => void;
    const held = new Promise<void>((r) => (release = r));
    const { selfReads } = await setUp(page, base, async (route) => (await held, json(route, 200, { items: [ME], total: 1, can: {} })));
    await expect(heading(page, 'Hello'), `G40 ${name}: FALLBACK WHILE THE READ IS ON ITS WAY`).toBeVisible();
    release();
    await expect(heading(page, 'Hello, Tia'), `G40 ${name}: GREETED BY FIRST NAME`).toBeVisible();
    expect(selfReads.length, `G40 ${name}: the person's own record is read with self=true`).toBeGreaterThan(0);
    await expect(page.getByText('{name}')).toHaveCount(0);
  });

  test(`G40 ${name}: a refused read keeps the fallback title`, async ({ page }) => {
    await setUp(page, base, (route) => json(route, 403, { code: 'access.query_denied', params: { query: QUERY } }));
    await expect(heading(page, 'Hello'), `G40 ${name}: FALLBACK WHEN REFUSED`).toBeVisible();
    await expect(page.getByText('{name}')).toHaveCount(0);
  });
}
