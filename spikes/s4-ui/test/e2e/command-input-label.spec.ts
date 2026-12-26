// G-PCW-31 (k-command-input-label): a command form's input named as a reference field of the record opens its picker
// on the record's label (the field's `label_column`), not on a bare id. Web and native, on oakridge's learner edit
// form run as a command whose input is the site, the records API mocked.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const STORED = { id: 'p1', status: 'active', first_name: 'Ada', last_name: 'Example', site_id: 's7', site_label: 'North campus', version: 2, _can: { edit: true } };

async function setUp(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  const forms: any[] = [];
  const visit = (n: any) => { if (n?.block === 'form@2') forms.push(n); for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit); };
  visit(files.pages['page.learners'].layout);
  const picker = forms.find((f) => f.props.mode === 'create').props.layout.flatMap((g: any) => g.fields).find((x: any) => x?.field === 'site_id');
  const edit = forms.find((f) => f.props.mode === 'edit');
  edit.props.command = 'learner.assign_group';
  edit.props.layout = [{ fields: [structuredClone(picker)] }];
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
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && id === 'p1') return json(route, 200, { record: STORED, ...STORED });
    if (kind === 'commands') return json(route, 200, { record: STORED });
    if (kind === 'meta' && entity === 'learner') {
      const m: any = meta(entity);
      const site = m.fields.find((f: any) => f.name === 'site_id');
      site.label_column = 'site_label';
      // the command asks the site as an input of the same name and target (as a pair's `change_referent` asks its manager)
      m.commands.assign_group.inputs = [{ name: 'site_id', type: 'uuid', label: 'Site', required: true, options: [], ref: site.ref, source: site.source ?? { where: {}, live: [], depends: [], fill: [], locked: [] } }];
      return json(route, 200, m);
    }
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'org_unit' && !id) return json(route, 200, { items: [{ id: 's7', name: 'North campus', display_name: 'North campus', can: {} }], total: 1, can: {} });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?edit=p1`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`COMMAND INPUT LABEL ${name}: THE INPUT'S PICKER OPENS ON THE RECORD'S LABEL`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await setUp(page, base);
    const site = page.getByRole('combobox', { name: /Site/ }).first();
    await expect(site).toHaveValue('North campus');
    await expect(page.getByText('s7', { exact: true })).toHaveCount(0);
    expect(errors).toEqual([]);
  });
