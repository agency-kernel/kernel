// G79: several reference items in one field. A form field whose picker says `multiple: true` lists the picker query's
// rows (reference items of one kind), adds each chosen one as a removable chip and sends the list of ids; reloaded,
// the chips come back with their labels. The filter bar offers the same field as "contains any of", sent as a
// `contains_any` term. The records API is mocked (the field is added to the entity meta here); the server's own
// checks are the kernel's tests.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { WEB } from './util';

const TENANT = 'oakridge-tutoring';
const SUBJECTS = 'q.ref_items.subjects';
const FIELD = 'subject_ids';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ITEMS = [
  { id: 'r-math', kind: 'subject', label: 'Maths', status: 'active' },
  { id: 'r-fr', kind: 'subject', label: 'French', status: 'active' },
  { id: 'r-hist', kind: 'subject', label: 'History', status: 'active' },
  { id: 'r-geo', kind: 'subject', label: 'Geography', status: 'active' },
];

/** The learner meta with a list of reference items (`json`, `ref: ref_item`, `multiple`), filterable. */
function learnerMeta() {
  const m: any = meta('learner');
  m.fields.push({ name: FIELD, type: 'json', nullable: true, required: false, label: 'Subjects', rules: { multiple: true }, ref: 'ref_item', label_column: null, options: [] });
  m.list.filter.push(FIELD);
  m.list.operators = { ...(m.list.operators ?? {}), [FIELD]: ['contains_any', 'is_empty', 'is_not_empty'], level: ['eq', 'in', 'not_in'] };
  return m;
}

async function setUp(page: Page) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[SUBJECTS] = { entity: 'ref_item', kind: 'list', fields: ['id', 'label', 'kind'], args: { 'f.kind': 'subject', sort: 'label' } };
  files.cedar.roles.manager.queries.push(SUBJECTS);
  const find = (n: any, id: string): any => (Array.isArray(n) ? n.map((x) => find(x, id)).find(Boolean) : n && typeof n === 'object' ? (n.id === id ? n : Object.values(n).map((x) => find(x, id)).find(Boolean)) : undefined);
  const page0 = files.pages['page.learners'];
  const form = find(page0, 'new_form');
  for (const g of form.props.layout) g.fields = g.fields.filter((x: any) => (typeof x === 'string' ? x : x.field) !== 'site_id');
  form.props.layout[0].fields.push({ field: FIELD, picker: { query: SUBJECTS, multiple: true } });
  // the edit form reads the field back (its record query returns it)
  find(page0, 'edit_form').props.layout[0].fields.push({ field: FIELD, picker: { query: SUBJECTS, multiple: true } });
  files.tenant.queries['q.learner.one'].fields.push(FIELD);
  const bar = find(page0, 'filters');
  bar.props.fields.push({ field: FIELD, query: SUBJECTS, value: 'id', option_label: 'label' });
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
  const saved: Record<string, any> = {};
  const posts: any[] = [];
  const lists: URLSearchParams[] = [];
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const u = new URL(req.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'records' && entity === 'learner' && !id && req.method() === 'POST') {
      const body = req.postDataJSON();
      const dry = u.searchParams.get('dry_run') === 'true';
      const rec = { id: 'l9', version: 1, status: 'active', ...body };
      if (!dry) (posts.push(body), (saved.l9 = rec));
      return json(route, dry ? 200 : 201, dry ? { record: rec } : rec);
    }
    if (kind === 'records' && entity === 'learner' && id === 'l9') return json(route, 200, { ...saved.l9, _can: { edit: true } });
    if (kind === 'records' && entity === 'ref_item' && !id) {
      const q = (u.searchParams.get('q') ?? '').toLowerCase();
      const items = ITEMS.filter((x) => x.label.toLowerCase().includes(q));
      return json(route, 200, { items, total: items.length, can: { create: false } });
    }
    if (kind === 'meta' && entity === 'learner') return json(route, 200, learnerMeta());
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && !id) lists.push(u.searchParams);
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return { posts, lists };
}

const chips = (page: Page) => page.locator('[data-node="new_form"] .mp-chip > span');

test('G79: pick three subjects as chips, remove one, save the ids; reloaded, the chips come back', async ({ page }) => {
  const api = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  await form.getByLabel('First name').fill('Gia');
  await form.getByLabel('Last name').fill('Learner');
  const box = form.locator(`#new_form-${FIELD}`);
  const options = form.locator('.ref-options [role="option"]');
  await box.click();
  await expect(options).toHaveText(['Maths', 'French', 'History', 'Geography']);
  await options.filter({ hasText: 'Maths' }).getByRole('button').click();
  await box.fill('ist');
  await expect(options).toHaveText(['History']);
  await options.getByRole('button').click();
  await expect(box).toHaveValue('');
  await box.click();
  // a chosen item is not offered again
  await expect(options).toHaveText(['French', 'Geography']);
  await options.filter({ hasText: 'Geography' }).getByRole('button').click();
  await expect(options, 'the list closes after a pick').toHaveCount(0);
  await box.click();
  await options.filter({ hasText: 'French' }).getByRole('button').click();
  await expect(chips(page)).toHaveText(['Maths', 'History', 'Geography', 'French']);
  await form.getByRole('button', { name: 'Remove Geography' }).click();
  await expect(chips(page)).toHaveText(['Maths', 'History', 'French']);
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => api.posts.length).toBe(1);
  expect(api.posts[0][FIELD]).toEqual(['r-math', 'r-hist', 'r-fr']);
  // The app closes the new form after the save (and rewrites the address): let it finish before opening the edit.
  await expect(form).toHaveCount(0);
  await expect(page).not.toHaveURL(/new=1/);
  // Reloaded as an edit of the saved record: the ids come back as chips with their labels.
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?edit=l9`);
  const edit = page.locator('[data-node="edit_form"]');
  await expect(edit).toBeVisible(); // reloaded sooner, the browser may still take the address before it
  await page.reload();
  await expect(edit.locator('.mp-chip > span')).toHaveText(['Maths', 'History', 'French']);
  expect(errors).toEqual([]);
});

test('G79: the filter bar offers the list field as "contains any of" and sends contains_any', async ({ page }) => {
  const api = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners`);
  const bar = page.locator('[data-node="filters"]');
  const term = bar.locator(`[data-group] > [data-field="${FIELD}"]`).first();
  await term.locator('select').first().selectOption('contains_any');
  await term.locator('input[type="checkbox"][value="r-math"]').check();
  await term.locator('input[type="checkbox"][value="r-fr"]').check();
  await bar.getByRole('button', { name: 'Apply' }).click();
  await expect.poll(() => api.lists.map((p) => p.get('filter')).filter(Boolean).at(-1)).toBe(JSON.stringify({ field: FIELD, op: 'contains_any', values: ['r-math', 'r-fr'] }));
});

// G-PCL-19 part 2: a multi-select picker's label sits as close to its box as any other field's label (no empty line
// between them, whether chips are chosen or not), at every width.
for (const width of [375, 768, 1440])
  test(`G-PCL-19 ${width}: THE PICKER'S LABEL SPACING IS THE OTHER FIELDS'`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await setUp(page);
    await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
    const form = page.locator('[data-node="new_form"]');
    await expect(form.locator(`#new_form-${FIELD}`)).toBeVisible();
    const gap = (control: string) =>
      form.locator(control).evaluate((el) => {
        const label = document.querySelector(`label[for="${el.id}"]`)!;
        return Math.round(el.getBoundingClientRect().top - label.getBoundingClientRect().bottom);
      });
    const text = await gap(`#new_form-first_name`);
    const picker = await gap(`#new_form-${FIELD}`);
    expect(Math.abs(picker - text), `G-PCL-19 ${width}: NO EMPTY LINE UNDER THE PICKER'S LABEL (text ${text}, picker ${picker})`).toBeLessThanOrEqual(2);
    const o = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(o, `G-PCL-19 ${width}: NO PAGE OVERFLOW`).toBeLessThanOrEqual(0);
  });
