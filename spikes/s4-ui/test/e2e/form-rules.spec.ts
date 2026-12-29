// ADR 033: a create form for a person whose entity declares form rules, on web and native. `/v1/meta` serves the rules
// (mocked here as the server resolves them); the form hides, asks and locks a field as the values change, never sends a
// hidden one, and follows a chosen related record as the records API serves it.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const MANAGER = '11111111-1111-4111-8111-111111111111';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PAGE = {
  format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create',
    layout: [{ fields: ['first_name', 'last_name', 'city', 'email', 'phone'] }] } }] },
};
const RULES: Record<string, object> = {
  last_name: { visible: "record.first_name != 'Solo'", when_hidden: 'clear' },
  city: { required: "record.first_name == 'Ada'", when_hidden: 'clear' },
  email: { read_only: "record.first_name == 'Locked'", when_hidden: 'clear' },
  phone: { visible: "related.manager != null && related.manager.kind == 'staff'", when_hidden: 'clear' },
};

/** The cancel of a session: its detail is asked for when the reason is `other` (rules on a command's inputs). */
const SESSION = { id: 'o1', title: 'Algebra', starts_at: '2026-12-01T16:00:00Z', ends_at: '2026-12-01T17:00:00Z', status: 'planned', time_zone: 'Europe/London', version: 1, _can: { cancel: true } };
const REASONS = ['site_closed', 'other'].map((value) => ({ value, label: value }));
const INPUTS = [
  { name: 'reason', type: 'text', label: 'Reason', required: true, options: REASONS, form: null },
  { name: 'detail', type: 'text', label: 'Detail', required: false, options: [], form: { visible: "inputs.reason == 'other'", required: "record.title == 'Algebra'", when_hidden: 'clear' } },
];

async function open(page: Page, base: string, managerKind: string, at = `page.person_new?boss=${MANAGER}`, role = 'manager', follows: Record<string, object> = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.person_new'] = structuredClone(PAGE);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: [role], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    // the manager chosen on the page before, fixed in the form (G26, added to the compiled document as form-values does)
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'block' && n.id === 'person') n.props = { ...n.props, values: { managed_by: 'params.boss' } };
      Object.values(n).forEach(visit);
    };
    visit(doc.root);
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const posts: { dry: boolean; body: any }[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = meta(entity);
      if (entity === 'individual') {
        m.fields = m.fields.map((f: any) => ({ ...f, form: RULES[f.name] ?? null, follows: follows[f.name] ?? null }));
        m.form = { relations: [{ name: 'manager', entity: 'individual', on: 'managed_by', to: 'id', where: {}, also: {} }], defaults: {}, time_zone: 'Europe/Paris' };
      }
      if (entity === 'occurrence') m.commands.cancel.inputs = INPUTS;
      return json(route, 200, m);
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === SESSION.id && req.method() === 'GET') return json(route, 200, SESSION);
    if (kind === 'records' && id === MANAGER) return json(route, 200, { id: MANAGER, kind: managerKind, city: 'Birch' });
    if (kind === 'records' && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      posts.push({ dry, body });
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'p9', ...body } } : { id: 'p9', ...body });
    }
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=${role}&client=web-1&locale=en#/${at}`);
  return posts;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`form rules ${name}: a field hides, is asked for and locks as the values change; a hidden one is not sent`, async ({ page }) => {
    const posts = await open(page, base, 'staff');
    const box = (label: RegExp) => page.getByRole('textbox', { name: label });
    const first = box(/^first name/i);
    await expect(box(/^last name/i)).toBeVisible();
    await box(/^last name/i).fill('Example');
    await first.fill('Ada');
    await expect(box(/^city/i), `FORM UI ${name}: required follows the values`).toHaveAttribute('aria-required', 'true');
    await first.fill('Locked');
    await expect(box(/^city/i)).not.toHaveAttribute('aria-required', 'true');
    await expect(box(/^email/i), `FORM UI ${name}: a read-only field takes no input`).toBeDisabled();
    await first.fill('Solo');
    await expect(box(/^last name/i), `FORM UI ${name}: the hidden field is still drawn`).toHaveCount(0);
    await expect(box(/^email/i)).toBeEnabled();
    await page.getByRole('button', { name: /save|create|add/i }).last().click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    const saved = posts.find((x) => !x.dry)!.body;
    expect(saved.first_name).toBe('Solo');
    expect('last_name' in saved, `FORM UI ${name}: a hidden field was sent`).toBe(false);
  });

  test(`form rules ${name}: a value typed before its field locks is neither shown nor sent`, async ({ page }) => {
    const posts = await open(page, base, 'staff');
    const box = (label: RegExp) => page.getByRole('textbox', { name: label });
    await box(/^last name/i).fill('Example');
    await box(/^email/i).fill('new@example.test');
    await box(/^first name/i).fill('Locked');
    await expect(box(/^email/i)).toBeDisabled();
    await expect(box(/^email/i), `FORM UI ${name}: a locked field shows a value that is not saved`).toHaveValue('');
    await page.getByRole('button', { name: /save|create|add/i }).last().click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    expect('email' in posts.find((x) => !x.dry)!.body, `FORM UI ${name}: a value typed before the lock was sent`).toBe(false);
    await box(/^first name/i).fill('Ada');
    await expect(box(/^email/i), `FORM UI ${name}: unlocked, the typed value is back`).toHaveValue('new@example.test');
  });

  test(`form rules ${name}: a condition follows the related record as its reader sees it`, async ({ page }) => {
    await open(page, base, 'tutor');
    await expect(page.getByRole('textbox', { name: /^first name/i })).toBeVisible();
    await expect(page.getByRole('textbox', { name: /^phone/i }), `FORM UI ${name}: the related record was not read`).toHaveCount(0);
  });

  test(`form rules ${name}: a command asks for an input when its condition holds, and never sends a hidden one`, async ({ page }) => {
    const posts = await open(page, base, 'staff', 'page.sessions?cancel=o1', 'coordinator');
    const form = page.getByRole('form', { name: /cancel/i });
    const detail = form.getByRole('textbox', { name: /^detail/i });
    const choose = async (value: string) => {
      if (name === 'web') return void (await form.getByRole('combobox', { name: /^reason/i }).selectOption(value));
      await form.getByRole('radio', { name: value }).click();
    };
    await expect(form).toBeVisible();
    await choose('other');
    await expect(detail, `FORM INPUT E2E ${name}: a shown input is asked for`).toHaveAttribute('aria-required', 'true');
    await detail.fill('Example');
    await choose('site_closed');
    await expect(detail, `FORM INPUT E2E ${name}: a hidden input is still drawn`).toHaveCount(0);
    await form.getByRole('button').last().click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    expect(posts.find((x) => !x.dry)!.body.inputs).toEqual({ reason: 'site_closed' });
  });

  test(`form rules ${name}: a field that follows another record shows its value, locked, and is not sent (ADR 046)`, async ({ page }) => {
    const posts = await open(page, base, 'staff', undefined, undefined, { city: { from: 'manager', field: 'city', while: "record.first_name == 'Twin'", when: {}, source: { kind: 'staff' } } });
    const box = (label: RegExp) => page.getByRole('textbox', { name: label });
    await box(/^last name/i).fill('Example');
    await box(/^city/i).fill('Typed');
    await box(/^first name/i).fill('Twin');
    await expect(box(/^city/i), `FOLLOW E2E ${name}: the field does not show its source`).toHaveValue('Birch');
    await expect(box(/^city/i)).toBeDisabled();
    await expect(page.getByText('The same as on the linked record', { exact: false }), `FOLLOW E2E ${name}: nothing says why it is locked`).toBeVisible();
    await page.getByRole('button', { name: /save|create|add/i }).last().click();
    await expect.poll(() => posts.filter((x) => !x.dry).length).toBe(1);
    expect('city' in posts.find((x) => !x.dry)!.body, `FOLLOW E2E ${name}: the copy was sent`).toBe(false);
    await box(/^first name/i).fill('Ada');
    await expect(box(/^city/i), `FOLLOW E2E ${name}: the person's own again`).toHaveValue('Typed');
    await expect(box(/^city/i)).toBeEnabled();
  });
}
