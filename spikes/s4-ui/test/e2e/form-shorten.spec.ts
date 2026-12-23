// k-learner-surname-limit in the browser: the create form of a learner says how much of the surname is kept, tied to
// its input for screen readers, before a mode is chosen too (the server then takes the field's default). The records
// API is mocked; its meta serves `shorten` as the kernel does.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const HINT = 'only the first 2 letters are kept';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

function learnerMeta(by_default: string | null) {
  const m = meta('learner');
  const shorten = { when: {}, by: 'mode', by_default, values: ['in_person'], letters: 2, mixed: false, with: ['first_name'] };
  m.fields = m.fields.map((f: any) => (f.name === 'last_name' ? { ...f, shorten } : f));
  return m;
}

async function open(page: Page, base: string, by_default: string | null) {
  const files: any = structuredClone(loadTenant(TENANT));
  const { bundle } = buildBundle(core, files);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const [, kind, entity, id] = new URL(route.request().url()).pathname.split('/').filter(Boolean);
    if (kind === 'meta') return entity === 'learner' ? json(route, 200, learnerMeta(by_default)) : blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
}

test('web: the surname says how much is kept while the mode is empty, and says it to a screen reader', async ({ page }) => {
  await open(page, WEB, 'in_person');
  const form = page.locator('[data-node="new_form"]');
  const surname = form.locator('#new_form-last_name');
  await surname.fill('Durand');
  await expect(form.locator('#new_form-mode'), 'no mode chosen').toHaveValue('');
  await expect(form.locator('#new_form-last_name-hint'), 'THE HINT shows with the default mode').toContainText(HINT);
  await expect(surname, 'THE HINT describes the input').toHaveAttribute('aria-describedby', /(^| )new_form-last_name-hint( |$)/);
  await expect(surname, 'what was typed stays').toHaveValue('Durand');
  await form.locator('#new_form-mode').selectOption('remote');
  await expect(form.locator('#new_form-last_name-hint'), 'a mode that keeps the name whole').toHaveCount(0);
});

test('web: with no default the form says nothing until a mode is chosen', async ({ page }) => {
  await open(page, WEB, null);
  const form = page.locator('[data-node="new_form"]');
  await form.locator('#new_form-last_name').fill('Durand');
  await expect(form.locator('#new_form-last_name-hint')).toHaveCount(0);
  await form.locator('#new_form-mode').selectOption('in_person');
  await expect(form.locator('#new_form-last_name-hint')).toContainText(HINT);
});

test('native: the surname says how much is kept while the mode is empty', async ({ page }) => {
  await open(page, NATIVE, 'in_person');
  await expect(page.getByTestId('ff-hint-last_name'), 'THE NATIVE HINT shows with the default mode').toContainText(HINT);
});
