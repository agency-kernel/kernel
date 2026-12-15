// x-decimal-ui in the browser: a field of type `decimal` (`rules.scale`: 2) on a records form. The stored value (a JSON
// string with exactly the scale's decimals, as the kernel serves it) shows in the reader's locale; a decimal typed is
// sent as the canonical string ("12.50"), never as a float and never rounded; a cleared field as null; text that is
// not a value of the field is marked invalid and sent as typed, so the server refuses it for that field. The records
// API is mocked; its meta serves the occurrence's `budget_other` as a decimal, as the kernel's decimal type will.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';
import { slotForm } from '../minutes-fixture';

const TENANT = 'oakridge-tutoring';
const QUERY = 'q.occurrence.budget';
const COMMAND = 'occurrence.update';
const EVENT = { id: 'o1', budget_other: '1234.50', status: 'planned', version: 2, _can: { edit: true } };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** The occurrence meta with `budget_other` a decimal of scale 2. */
function decimalMeta() {
  const m = meta('occurrence');
  m.fields = m.fields.map((f: any) => (f.name === 'budget_other' ? { ...f, type: 'decimal', rules: { scale: 2 } } : f));
  return m;
}

async function setUp(page: Page, base: string, locale: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[QUERY] = { entity: 'occurrence', kind: 'one', fields: ['id', 'budget_other', 'status'], params: { id: 'string' } };
  files.tenant.commands = [...new Set([...(files.tenant.commands ?? []), COMMAND])];
  const r = files.cedar.roles.coordinator;
  r.queries = [...new Set([...r.queries, QUERY])];
  r.commands = [...new Set([...r.commands, COMMAND])];
  const form = slotForm(files);
  form.props = { ...form.props, entity: 'occurrence', command: COMMAND, record: { query: QUERY, args: { id: 'params.edit' } }, layout: [{ fields: ['budget_other'] }] };
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['coordinator'], size: size as any, client, locale, route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const writes: any[] = [];
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') return entity === 'occurrence' ? json(route, 200, decimalMeta()) : blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'occurrence' && id === 'o1' && route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      // the kernel's rule (x-decimal-field): a string with at most the scale's decimals, else 422 for the field
      const v = body.budget_other;
      if (v !== undefined && v !== null && !/^-?\d+(\.\d{1,2})?$/.test(String(v)))
        return json(route, 422, { code: /^-?\d+\.\d+$/.test(String(v)) ? 'field.decimal_scale' : 'field.decimal_invalid', params: { field: 'budget_other' } });
      if (!u.searchParams.get('dry_run')) writes.push(body);
      return json(route, 200, u.searchParams.get('dry_run') ? { record: { ...EVENT, ...body } } : { ...EVENT, ...body });
    }
    if (kind === 'records' && entity === 'occurrence' && id === 'o1') return json(route, 200, EVENT);
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=${locale}#/page.learners?edit=o1`);
  return writes;
}

const budget = (page: Page) => page.locator('input[data-decimal-scale="2"]');

test('x-decimal-ui: a decimal is shown in the locale and sent as the canonical string at its scale', async ({ page }) => {
  const writes = await setUp(page, WEB, 'en');
  await expect(budget(page), 'the served string, in the input').toHaveValue('1234.50');
  await budget(page).fill('980.2');
  await expect(budget(page)).not.toHaveAttribute('aria-invalid', 'true');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0].budget_other, 'x-decimal-ui: 980.2 is sent as the string "980.20", never a float').toBe('980.20');
});

test('x-decimal-ui in French: a comma marks the decimals; a third decimal is refused, never rounded', async ({ page }) => {
  const writes = await setUp(page, WEB, 'fr');
  await expect(budget(page)).toHaveValue('1234,50');
  await budget(page).fill('12,505');
  await expect(budget(page), 'more decimals than the scale').toHaveAttribute('aria-invalid', 'true');
  await page.getByRole('button', { name: 'Enregistrer', exact: true }).click();
  // sent as its digits, so the server refuses it for its scale; nothing written, the field shows why
  await expect(page.locator('[aria-invalid="true"]').first()).toBeVisible();
  expect(writes, 'x-decimal-ui: 12,505 is never rounded and written').toEqual([]);
  await budget(page).fill('12,5');
  await expect(budget(page)).not.toHaveAttribute('aria-invalid', 'true');
  await page.getByRole('button', { name: 'Enregistrer', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0].budget_other, 'x-decimal-ui: 12,5 in French is "12.50"').toBe('12.50');
});

test('x-decimal-ui: a cleared decimal is sent as null', async ({ page }) => {
  const writes = await setUp(page, WEB, 'en');
  await expect(budget(page)).toHaveValue('1234.50');
  await budget(page).fill('');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0].budget_other).toBeNull();
});

test('x-decimal-ui native: a decimal typed in French is sent as the canonical string', async ({ page }) => {
  const writes = await setUp(page, NATIVE, 'fr');
  const box = page.getByTestId('ff-decimal');
  await expect(box).toHaveValue('1234,50');
  await box.fill('7,5');
  await page.getByRole('button', { name: 'Enregistrer', exact: true }).click();
  await expect.poll(() => writes.length, { message: 'x-decimal-ui native: the form writes' }).toBe(1);
  expect(writes[0].budget_other, 'x-decimal-ui native: 7,5 in French is "7.50"').toBe('7.50');
});
