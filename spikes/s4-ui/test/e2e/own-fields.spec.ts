// ADR 038: the fields a tenant added show in a form and on a record page that ask for them (`own_fields`), as the
// server serves them to the reader: their labels, their choices, the values of the record. A write holds them under
// `x`; a refusal of one shows at it. The records API is mocked; who reads and writes one is the server's
// (crates/server/tests/tenant_fields.rs).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const option = (value: string, label: string, retired = false) => ({ value, label, retired });
const COLOURS = [option('c-red', 'Red'), option('c-blue', 'Blue'), option('c-old', 'Sepia', true)];
const own = (code: string, type: string, label: string, more: object = {}) => ({ name: `x.${code}`, code, type, label, required: false, rules: {}, options: [], ...more });
const FIELDS = [
  own('badge', 'text', 'Badge number', { required: true }),
  own('fee', 'decimal', 'Fee'),
  own('keen', 'bool', 'Keen'),
  own('since', 'date', 'Member since'),
  own('colour', 'choice', 'Colour', { options: COLOURS }),
  own('shades', 'choices', 'Shades', { options: COLOURS }),
];
const X = { badge: 'B1', fee: '10.5000', keen: true, since: '2026-03-02', colour: 'c-old', shades: ['c-red'] };

/** `x`: what the reader reads of the record; `fields`: what the metadata offers them; `stays`: the edit form stays open after its save; `self`: the reader is the record's own person, who changes these fields. */
async function setUp(page: Page, more: { x?: object; fields?: object[]; stays?: boolean; self?: string[]; columns?: number; file?: string[] } = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const find = (n: any, is: (x: any) => boolean): any => (Array.isArray(n) ? n.map((x) => find(x, is)).find(Boolean) : n && typeof n === 'object' ? (is(n) ? n : Object.values(n).map((x) => find(x, is)).find(Boolean)) : undefined);
  const learners = files.pages['page.learners'];
  const form = find(learners, (n) => n.id === 'new_form');
  for (const g of form.props.layout) g.fields = g.fields.filter((x: any) => (typeof x === 'string' ? x : x.field) !== 'site_id');
  for (const id of ['new_form', 'edit_form']) find(learners, (n) => n.id === id).props.own_fields = { group: { t: 'sec.notes' }, columns: { compact: 1, expanded: 2 } };
  find(learners, (n) => n.block === 'detail@1').props.own_fields = { label: { t: 'sec.notes' } };
  if (more.columns) find(learners, (n) => n.block === 'table@2').props.own_fields = { max: more.columns };
  if (more.file) find(learners, (n) => n.block === 'table@2').props.export = more.file.length ? { fields: more.file } : {};
  if (more.stays) delete find(learners, (n) => n.id === 'edit_form').props.on_success;
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api ?? 'mock', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    const { doc } = compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! });
    const mine = more.self && find(doc, (n) => n.id === 'edit_form');
    if (mine) mine.props.self_update = more.self;
    return json(route, 200, doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  const record = { id: 'l5', version: 3, status: 'active', first_name: 'Ola', last_name: 'Learner', x: more.x ?? X };
  const sent: any[] & { previews?: number } = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    const dry = u.searchParams.get('dry_run') === 'true';
    if (kind === 'meta' && entity === 'learner') return json(route, 200, { ...meta('learner'), own_fields: more.fields ?? FIELDS, messages: { 'reason.field.missing': '{field} is required' } });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && entity === 'learner' && ['POST', 'PATCH'].includes(req.method())) {
      const body = req.postDataJSON();
      if (dry) sent.previews = (sent.previews ?? 0) + 1;
      else sent.push(body);
      if (!id && !body.x?.badge) return json(route, 422, { code: 'field.missing', params: { field: 'x.badge' } });
      const rec = { ...record, ...body, x: { ...record.x, ...body.x } };
      return json(route, 200, dry ? { record: rec } : rec);
    }
    if (kind === 'records' && entity === 'learner' && id === 'l5') return json(route, 200, { ...record, _can: more.self ? { edit: false, self_update: true } : { edit: true } });
    if (kind === 'records' && entity === 'learner' && !id && more.columns) return json(route, 200, { items: [record, { id: 'l6', version: 1, status: 'active', first_name: 'Pia', last_name: 'Learner', x: {} }], total: 2, can: { create: true } });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return sent;
}
const go = (page: Page, base: string, args: string) => page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?${args}`);

test('ADR 038: an edit shows the values the reader reads, and sends what changed under x', async ({ page }) => {
  const sent = await setUp(page);
  await go(page, WEB, 'edit=l5');
  const at = (code: string) => page.locator(`[id="edit_form-x.${code}"]`);
  await expect(at('badge')).toHaveValue('B1');
  await expect(at('fee')).toHaveValue('10.5000');
  await expect(at('since')).toHaveValue('2026-03-02');
  await expect(at('keen')).toBeChecked();
  // the retired choice stays while the record holds it, and is offered nowhere else
  await expect(at('colour').locator('option')).toHaveText(['—', 'Red', 'Blue', 'Sepia']);
  await expect(at('shades').locator('label')).toHaveText(['Red', 'Blue']);
  await at('badge').fill('');
  await at('keen').uncheck();
  await at('colour').selectOption({ label: 'Blue' });
  await at('shades').getByLabel('Blue').check();
  await page.locator('[data-node="edit_form"]').getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0].x).toEqual({ badge: null, keen: false, colour: 'c-blue', shades: ['c-red', 'c-blue'] });
  expect(Object.keys(sent[0]).filter((k) => k.startsWith('x.')), 'none beside x').toEqual([]);
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: a person is shown the fields given to them on their own record, and sends those alone`, async ({ page }) => {
    const share = own('share', 'text', 'May we tell your story?', { by_person: true });
    const sent = await setUp(page, { self: ['first_name'], fields: [...FIELDS, share], x: { badge: 'B1', share: 'no' } });
    await go(page, base, 'edit=l5');
    const answer = page.getByRole('textbox', { name: 'May we tell your story?' });
    await expect(answer).toHaveValue('no');
    await expect(page.getByRole('textbox', { name: 'Badge number' }), "A FIELD THEY ONLY READ IS ASKED").toHaveCount(0);
    await answer.fill('yes');
    await page.getByRole('button', { name: 'Save', exact: true }).last().click();
    await expect.poll(() => sent.length).toBe(1);
    const { version, ...body } = sent[0];
    expect(body, 'SENT MORE THAN THEIRS').toEqual({ first_name: 'Ola', x: { share: 'yes' } });
  });
}

test('ADR 038: a create asks for a required field at that field, and leaves out what is empty', async ({ page }) => {
  const sent = await setUp(page);
  await go(page, WEB, 'new=1');
  const form = page.locator('[data-node="new_form"]');
  await expect(form.getByText('Badge number *')).toBeVisible();
  await form.getByLabel('First name').fill('Gia');
  await form.getByRole('button', { name: /save|create|add/i }).last().click();
  await expect(page.locator('[id="new_form-x.badge-err"]')).toHaveText('Badge number is required');
  await page.locator('[id="new_form-x.badge"]').fill('B7');
  await form.getByRole('button', { name: /save|create|add/i }).last().click();
  await expect.poll(() => sent.length).toBe(2);
  expect(sent[1].x).toEqual({ badge: 'B7' });
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: one edit is previewed once, not for as long as the form stays open`, async ({ page }) => {
    const sent = await setUp(page);
    await go(page, base, 'edit=l5');
    const badge = page.getByRole('textbox', { name: 'Badge number' });
    await expect(badge).toHaveValue('B1');
    await badge.fill('B2');
    await expect.poll(() => sent.previews).toBe(1);
    // several times the wait before a preview: one more would have gone by then
    await page.waitForTimeout(3000);
    expect(sent.previews, 'PREVIEWED AGAIN').toBe(1);
    await badge.fill('B3');
    await expect.poll(() => sent.previews, 'the next edit is').toBe(2);
  });
}

test('ADR 038: the form, still open with its edit, follows a change of size, and a save that stays previews nothing', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  const sent = await setUp(page, { stays: true });
  await go(page, WEB, 'edit=l5');
  const badge = page.locator('[id="edit_form-x.badge"]');
  const columns = () => badge.evaluate((e) => getComputedStyle(e.closest('.form-grid')!).gridTemplateColumns.split(' ').length);
  await expect(badge).toHaveValue('B1');
  expect(await columns()).toBe(2);
  await badge.fill('B2');
  await expect.poll(() => sent.previews).toBe(1);
  await page.setViewportSize({ width: 400, height: 900 });
  await expect.poll(columns, 'THE GROUP OF THE OTHER SIZE').toBe(1);
  await expect(badge).toHaveValue('B2');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => sent.length).toBe(1);
  await page.waitForTimeout(1500);
  expect(sent.previews, 'PREVIEWED WITHOUT AN EDIT').toBe(1);
});

test('ADR 038: a form and a page show only the fields the reader reads on that record', async ({ page }) => {
  const sent = await setUp(page, { x: { badge: 'B1' } });
  await go(page, WEB, 'edit=l5');
  await expect(page.locator('[id="edit_form-x.badge"]')).toHaveValue('B1');
  await expect(page.locator('[id^="edit_form-x."]:not([id$="-label"])')).toHaveCount(1);
  await page.locator('[id="edit_form-x.badge"]').fill('B2');
  await page.locator('[data-node="edit_form"]').getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0].x, 'a hidden field is never sent').toEqual({ badge: 'B2' });
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: a form that stays after its save sends a value put back`, async ({ page }) => {
    const sent = await setUp(page, { stays: true });
    await go(page, base, 'edit=l5');
    const badge = page.getByRole('textbox', { name: 'Badge number' });
    await expect(badge).toHaveValue('B1');
    for (const [i, v] of ['B2', 'B1'].entries()) {
      await badge.fill(v);
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await expect.poll(() => sent.length).toBe(i + 1);
      expect(sent[i].x, 'PUT BACK, NOT SENT').toEqual({ badge: v });
    }
  });

  // Required since the record was made: only who edits that field owes it a value.
  test(`ADR 038 ${name}: a field left as it is stored is not sent, so it refuses no other change`, async ({ page }) => {
    const sent = await setUp(page, { x: { ...X, badge: null } });
    await go(page, base, 'edit=l5');
    await expect(page.getByLabel('Fee', { exact: true })).toHaveValue('10.5000');
    await page.getByLabel('First name').fill('Olga');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0].first_name).toBe('Olga');
    expect(sent[0], 'UNCHANGED SENT').not.toHaveProperty('x');
  });
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: a record page shows them in their own words`, async ({ page }) => {
    await setUp(page);
    await go(page, base, 'id=l5');
    for (const [label, text] of [['Badge number', 'B1'], ['Fee', '10.5000'], ['Keen', '✓'], ['Member since', '03/02/2026'], ['Colour', 'Sepia'], ['Shades', 'Red']]) {
      const k = page.getByText(label, { exact: true });
      await expect(k).toBeVisible();
      await expect(k.locator('xpath=..')).toContainText(text);
    }
  });
}

test('ADR 038 native: the form holds them too', async ({ page }) => {
  const sent = await setUp(page);
  await go(page, NATIVE, 'edit=l5');
  const badge = page.getByRole('textbox', { name: 'Badge number' });
  await expect(badge).toHaveValue('B1');
  await badge.fill('B2');
  await page.getByRole('checkbox', { name: 'Keen' }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0].x).toEqual({ badge: 'B2', keen: false });
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: a list shows the first of them as columns, empty where the reader does not read one`, async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 900 });
    await setUp(page, { columns: 5 });
    await go(page, base, '');
    for (const h of ['Badge number', 'Fee', 'Keen', 'Member since', 'Colour']) await expect(page.getByText(h, { exact: true })).toBeVisible();
    await expect(page.getByText('Shades', { exact: true })).toHaveCount(0);
    for (const v of ['B1', '10.5000', '03/02/2026', 'Sepia']) await expect(page.getByText(v, { exact: true })).toBeVisible();
    await expect(page.getByText('Pia', { exact: false }).first()).toBeVisible();
  });
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 038 ${name}: a phone's cards leave them out, and a narrow list says which it hides`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 800 });
    await setUp(page, { columns: 5 });
    await go(page, base, '');
    await expect(page.getByText('Ola', { exact: false }).first()).toBeVisible();
    await expect(page.getByText('B1', { exact: false }), 'UNLABELLED ON A CARD').toHaveCount(0);
    await page.setViewportSize({ width: 900, height: 800 });
    await expect(page.getByText(/^Hidden at this width: .*Colour/)).toBeVisible();
    await expect(page.getByRole('columnheader', { name: 'Colour' })).toHaveCount(0);
    await expect(page.getByRole('columnheader', { name: 'First name' })).toBeVisible();
  });
}

for (const [what, file, start] of [['its named fields', ['first_name'], 'first_name'], ['its columns', [], 'last_name,first_name,level']] as const) {
  test(`ADR 038: the file of a list holds them after ${what}`, async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 900 });
    await setUp(page, { columns: 2, file: [...file] });
    await go(page, WEB, '');
    await expect(page.getByText('B1', { exact: true })).toBeVisible();
    const asked = page.waitForRequest((r) => r.url().includes('export.csv'));
    await page.getByRole('button', { name: /export/i }).click();
    const fields = new URL((await asked).url()).searchParams.get('fields')!;
    expect(fields.startsWith(start), fields).toBe(true);
    expect(fields.endsWith('x.badge,x.fee'), fields).toBe(true);
  });
}
