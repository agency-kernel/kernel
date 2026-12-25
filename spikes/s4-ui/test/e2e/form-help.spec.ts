// k-form-help (G-PCW-9): a form field's help is drawn under it and read out with it, whatever control the field is, on
// web and native; a field without one names nothing.
import { test, expect, type Locator, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
/** Each kind of control, laid out over text fields: the first name stays a text box. */
const KINDS: Record<string, object> = {
  phone: { type: 'bool', options: [] },
  city: { type: 'text', options: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }] },
  notes: { type: 'json', rules: { multiple: true }, options: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }] },
  email: { type: 'int', rules: { min: 1, max: 5 }, options: [] },
};
const HELP = 'Agency settings';
const HELPED = ['first_name', ...Object.keys(KINDS)];
const PAGE = {
  format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create',
    layout: [{ fields: [...HELPED.map((field) => ({ field, help: { t: 'title.settings' } })), 'last_name'] }] } }] },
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
    const doc = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = structuredClone(meta(entity));
      m.fields = m.fields.map((x: any) => ({ ...x, ...(KINDS[x.name] ? { rules: {}, nullable: true, required: false, ...KINDS[x.name] } : {}), form: null }));
      m.form = { relations: [], defaults: {}, time_zone: 'Europe/Paris' };
      return json(route, 200, m);
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.person_new`);
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`k-form-help ${name}: each field's help is under it and described by it`, async ({ page }) => {
    await open(page, base);
    const form = page.getByRole('form', { name: 'Learners' });
    await expect(form.getByText(HELP, { exact: true })).toHaveCount(HELPED.length);
    const first = form.getByRole('textbox', { name: /^First name/ });
    const controls: [string, Locator][] = [
      ['text', first],
      ['yes or no', form.getByRole('checkbox', { name: /^Phone/ })],
      ['one of a list', name === 'web' ? form.getByRole('combobox', { name: /^City/ }) : form.getByRole('radiogroup', { name: /^City/ })],
      ['several of a list', form.getByRole('group', { name: /^Notes/ })],
      ['a scale', name === 'web' ? form.getByRole('group', { name: /^Email/ }) : form.getByRole('radiogroup', { name: /^Email/ })],
    ];
    for (const [kind, control] of controls) await expect(control, `HELP ${name}: not read out with ${kind}`).toHaveAccessibleDescription(HELP);
    await expect(form.getByRole('textbox', { name: /^Last name/ })).toHaveAccessibleDescription('');
  });
}
