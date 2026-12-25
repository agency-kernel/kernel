// k-form-yes-no (G-PCW-20): a yes/no field of a records form is a checkbox, never a text box, and the write carries a
// boolean, on web and native. One the create must send starts at "no"; an optional one, or one the server fills, is
// "not set" and stays out of the write until it is touched; an optional one can be emptied again.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
/** Laid out as text fields, answered by the API as yes/no ones: one to send, one optional, one with a default. */
const YES_NO: Record<string, object> = {
  phone: { label: 'Swims', nullable: false, required: true },
  notes: { label: 'Photos agreed', nullable: true, required: false },
  city: { label: 'Newsletter', nullable: false, required: false },
  // not laid out
  email: { label: 'May leave alone', nullable: true, required: false },
};
const DRAWN = Object.keys(YES_NO).filter((f) => f !== 'email');
const PAGE = {
  format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create',
    layout: [{ group: { t: 'sec.identity' }, fields: ['first_name', ...DRAWN, { field: 'last_name', show_if: '!form.phone' }] }] } }] },
};

async function open(page: Page, base: string, values: Record<string, string> = {}, rules: Record<string, object> = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.person_new'] = structuredClone(PAGE);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const doc: any = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc;
    // the form's `values`, added to the compiled document as form-values does
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.type === 'block' && n.id === 'person') n.props = { ...n.props, values };
      Object.values(n).forEach(visit);
    };
    visit(doc.root);
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const writes: any[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && req.method() === 'POST') {
      const dry = u.searchParams.get('dry_run') === 'true';
      if (!dry) writes.push(req.postDataJSON());
      return json(route, dry ? 200 : 201, dry ? { record: { id: 'p9' } } : { id: 'p9' });
    }
    if (kind === 'meta') {
      if (!blueprints[entity]) return json(route, 404, {});
      const m: any = structuredClone(meta(entity));
      m.fields = m.fields.map((x: any) => ({ ...x, ...(YES_NO[x.name] ? { type: 'bool', rules: {}, options: [], ...YES_NO[x.name] } : {}), form: rules[x.name] ?? null }));
      m.form = { relations: [], defaults: {}, time_zone: 'Europe/Paris' };
      return json(route, 200, m);
    }
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.person_new`);
  return writes;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`k-form-yes-no ${name}: a yes/no field is a checkbox and sends a boolean`, async ({ page }) => {
    const writes = await open(page, base);
    const form = page.getByRole('form', { name: 'Learners' });
    const box = (l: string) => form.getByRole('checkbox', { name: new RegExp(`^${l}`) });
    const save = async () => {
      const n = writes.length;
      await form.getByRole('button', { name: /save/i }).click();
      await expect.poll(() => writes.length).toBe(n + 1);
      const { phone, notes, city } = writes[n];
      return { phone, notes, city };
    };
    await expect(box('Swims'), `YES NO ${name}: a text box is drawn`).toBeVisible();
    await expect(box('Swims')).toBeChecked({ checked: false });
    await expect(box('Photos agreed'), 'YES NO: an unset box says "no"').toBeChecked({ indeterminate: true });
    await expect(box('Newsletter')).toBeChecked({ indeterminate: true });
    await expect(form.getByText('Not set')).toHaveCount(2);
    await form.getByRole('textbox', { name: /^First name/ }).fill('Ada');
    expect(await save(), 'YES NO UNTOUCHED: "no" is sent only where it is shown').toEqual({ phone: false, notes: undefined, city: undefined });

    // `show_if` reads the box as it is shown: "no" until it is ticked
    const last = form.getByRole('textbox', { name: /^Last name/ });
    await expect(last).toBeVisible();
    await box('Swims').click();
    await expect(last).toBeHidden();
    await box('Photos agreed').click();
    await box('Newsletter').click();
    await box('Newsletter').click();
    expect(await save(), 'YES NO SENT: a boolean').toEqual({ phone: true, notes: true, city: false });

    // only the optional one can be emptied again
    const clear = form.getByRole('button', { name: /^clear photos agreed/i });
    await expect(clear).toHaveCount(1);
    await clear.click();
    await expect(box('Photos agreed')).toBeChecked({ indeterminate: true });
    expect((await save()).notes ?? null, 'YES NO CLEARED').toBe(null);
  });

  test(`k-form-yes-no ${name}: Space ticks and unticks the box`, async ({ page }) => {
    await open(page, base);
    const box = page.getByRole('form', { name: 'Learners' }).getByRole('checkbox', { name: /^Swims/ });
    await box.focus();
    await page.keyboard.press('Space');
    await expect(box, `YES NO SPACE ${name}`).toBeChecked();
    await page.keyboard.press('Space');
    await expect(box).toBeChecked({ checked: false });
  });

  test(`k-form-yes-no ${name}: a form's values are booleans, for a field it draws or not, in the write and its rules`, async ({ page }) => {
    // the last name shows, and is sent, while the newsletter is a "yes"
    const writes = await open(page, base, { city: "'true'", email: "'true'" }, { last_name: { visible: 'record.city == true', when_hidden: 'clear' } });
    const form = page.getByRole('form', { name: 'Learners' });
    await expect(form.getByRole('checkbox', { name: /^Newsletter/ })).toBeChecked();
    await expect(form.getByRole('checkbox', { name: /^May leave alone/ })).toHaveCount(0);
    await form.getByRole('textbox', { name: /^First name/ }).fill('Ada');
    await form.getByRole('textbox', { name: /^Last name/ }).fill('Example');
    await form.getByRole('button', { name: /save/i }).click();
    await expect.poll(() => writes.length).toBe(1);
    expect(writes[0].email, `YES NO FIXED ${name}: the text was sent`).toBe(true);
    expect(writes[0].city).toBe(true);
    expect(writes[0].last_name, `YES NO RULES ${name}: the write's rules read the text`).toBe('Example');
  });
}
