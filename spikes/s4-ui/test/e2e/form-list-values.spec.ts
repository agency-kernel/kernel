// G-PCA-1: a records form's `values` give a multi-select field a list of options (`modes: [in_person]`). A page with
// a create form for a person lays `modes` out; it starts with "in_person" chosen and "remote" not, on web and native.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PAGE = {
  format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create', values: { modes: ['in_person'] },
    layout: [{ group: { t: 'sec.identity' }, fields: ['first_name', 'last_name', 'modes'] }] } }] },
};

async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.person_new'] = structuredClone(PAGE);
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
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.person_new`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`G-PCA-1 ${name}: a multi-select field starts with the form's list of options`, async ({ page }) => {
    await open(page, base);
    const inPerson = page.getByRole('checkbox', { name: /in_person|in person/i });
    await expect(inPerson).toBeVisible();
    await expect(inPerson, `G-PCA-1 ${name}: LIST VALUE STARTS THE FIELD`).toBeChecked();
    await expect(page.getByRole('checkbox', { name: /remote/i })).not.toBeChecked();
  });
