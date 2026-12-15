// G63 in the browser: a field event's budget (occurrence `budget_other`, cents; `staff_fte`, hundredths) on a form
// with `widget: money_cents` and `widget: hundredths`: the stored integers show as decimals in the reader's locale, a
// decimal typed is sent back as the exact integer, a cleared field as null, and text that is not an amount sends
// nothing (marked invalid). Oakridge's learners edit drawer made an occurrence budget form; the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';
import { slotForm } from '../minutes-fixture';

const TENANT = 'oakridge-tutoring';
const QUERY = 'q.occurrence.budget';
const COMMAND = 'occurrence.update';
const EVENT = { id: 'o1', budget_other: 123450, staff_fte: 150, status: 'planned', version: 2, _can: { edit: true } };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, locale: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[QUERY] = { entity: 'occurrence', kind: 'one', fields: ['id', 'budget_other', 'staff_fte', 'status'], params: { id: 'string' } };
  files.tenant.commands = [...new Set([...(files.tenant.commands ?? []), COMMAND])];
  const r = files.cedar.roles.coordinator;
  r.queries = [...new Set([...r.queries, QUERY])];
  r.commands = [...new Set([...r.commands, COMMAND])];
  const form = slotForm(files);
  form.props = {
    ...form.props,
    entity: 'occurrence',
    command: COMMAND,
    record: { query: QUERY, args: { id: 'params.edit' } },
    layout: [{ fields: [{ field: 'budget_other', widget: 'money_cents' }, { field: 'staff_fte', widget: 'hundredths' }] }],
  };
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
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'occurrence' && id === 'o1' && route.request().method() === 'PATCH') {
      const body = route.request().postDataJSON();
      if (!u.searchParams.get('dry_run')) writes.push(body);
      return json(route, 200, u.searchParams.get('dry_run') ? { record: { ...EVENT, ...body } } : { ...EVENT, ...body });
    }
    if (kind === 'records' && entity === 'occurrence' && id === 'o1') return json(route, 200, EVENT);
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=coordinator&client=web-1&locale=${locale}#/page.learners?edit=o1`);
  return writes;
}

const money = (page: Page) => page.locator('input[data-widget="money_cents"]');
const fte = (page: Page) => page.locator('input[data-widget="hundredths"]');

test('G63: a budget entered as a decimal is stored as cents, hundredths as an integer', async ({ page }) => {
  const writes = await setUp(page, 'en');
  await expect(money(page), 'the stored cents show as a decimal amount').toHaveValue('1234.50');
  await expect(fte(page), 'the stored hundredths show as a decimal').toHaveValue('1.5');
  await money(page).fill('980.29');
  await fte(page).fill('');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0].budget_other, 'G63: 980.29 is 98029 cents exactly').toBe(98029);
  expect(writes[0].staff_fte, 'a cleared field is null').toBeNull();
});

test('G63 in French: a comma marks the decimals; text that is not an amount is invalid and sends nothing new', async ({ page }) => {
  const writes = await setUp(page, 'fr');
  await expect(money(page)).toHaveValue('1234,50');
  await fte(page).fill('2,25');
  await money(page).fill('-3');
  await expect(money(page), 'a negative is refused at the input').toHaveAttribute('aria-invalid', 'true');
  await money(page).fill('12,5');
  await expect(money(page)).not.toHaveAttribute('aria-invalid', 'true');
  await page.getByRole('button', { name: 'Enregistrer', exact: true }).click();
  await expect.poll(() => writes.length).toBe(1);
  expect(writes[0].budget_other).toBe(1250);
  expect(writes[0].staff_fte).toBe(225);
});
