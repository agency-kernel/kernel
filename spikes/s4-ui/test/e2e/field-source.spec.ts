// ADR 035: choices that depend on another field of the form. The dependants wait for their parent, then offer only what
// fits it; the only option left is chosen; a changed parent clears one choice and prunes a list, and the form sends
// what it cleared. A choice fills other fields, which stay the person's to change. The records API is mocked (the fields are added to the entity meta here); the server's own check is
// crates/server/tests/field_sources.rs.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const TYPES = 'q.ref_items.types';
const ACTS = 'q.ref_items.acts';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const ITEMS = [
  { id: 't-sport', kind: 'activity_type', label: 'Sport', code: 'S1', status: 'active' },
  { id: 't-art', kind: 'activity_type', label: 'Art', code: 'A1', status: 'active' },
  { id: 'a-judo', kind: 'activity', link_id: 't-sport', label: 'Judo', status: 'active' },
  { id: 'a-yoga', kind: 'activity', link_id: 't-sport', label: 'Yoga', status: 'active' },
  { id: 'a-fence', kind: 'activity', link_id: 't-sport', label: 'Fencing', status: 'archived' },
  { id: 'a-clay', kind: 'activity', link_id: 't-art', label: 'Clay', status: 'active' },
];
type Node = { and?: Node[]; or?: Node[]; field?: string; op?: string; value?: unknown; values?: unknown[] };
const holds = (n: Node, r: any): boolean =>
  n.and ? n.and.every((x) => holds(x, r)) : n.or ? n.or.some((x) => holds(x, r)) : n.op === 'eq' ? r[n.field!] === n.value : n.op === 'in' ? n.values!.includes(r[n.field!]) : n.op === 'contains' ? r[n.field!].toLowerCase().includes(String(n.value).toLowerCase()) : false;

/** The learner meta with a type, one activity of that type and several. */
function learnerMeta(search: object | null = null, short = false) {
  const m: any = meta('learner');
  const field = (name: string, label: string, more: object) => ({ name, type: 'uuid', nullable: true, required: false, label, rules: {}, ref: 'ref_item', label_column: null, options: [], ...more });
  const source = { where: { kind: 'activity' }, live: ['active'], depends: [{ on: 'type_id', match: 'link_id', or_empty: false, when_empty: 'none' }], code: null, search: null, auto_select: true, fill: [{ pick: 'label', to: 'act_text' }], locked: [] };
  m.fields.push(field('type_id', 'Type', { source: { where: {}, live: [], depends: [], fill: [{ join: ['label', 'code'], with: ' ', to: 'kind_text' }], locked: [] } }), field('club_id', 'Club', { source: { where: {}, live: [], depends: [], other: 'club_other' } }), { ...field('club_other', 'Which club', { type: 'text' }), ref: null }, { ...field('line', 'Address', { type: 'text', source: { where: {}, live: [], depends: [], connector: 'address', fill: [{ pick: 'street', to: 'line' }, { pick: 'town', to: 'town' }], locked: [] } }), ref: null }, { ...field('town', 'Town', { type: 'text' }), ref: null }, ...[['kind_text', 'Kind text'], ['act_text', 'Activity text']].map(([n, l]) => ({ ...field(n, l, { type: 'text' }), ref: null })), field('act_id', 'Activity', { source }), field('act_ids', 'Activities', { type: 'json', rules: { multiple: true }, source: { ...source, search, auto_select: false, fill: [] } }));
  // the hint under the address: only its first letters are kept
  if (short) m.fields.find((f: any) => f.name === 'line').shorten = { when: {}, by: 'town', by_default: 'x', values: ['x'], letters: 2, mixed: false, with: [] };
  return m;
}

/** `search`: the source's own search of the list field; `filter`: a filter the activities query has of its own;
 *  `words`: the `show_if` of the "Other" field; `items`: entries before the usual ones, `page`: the most a page holds;
 *  `short`: the address shows a hint. */
async function setUp(page: Page, more: { search?: object; filter?: object; words?: string; items?: typeof ITEMS; page?: number; short?: boolean } = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.tenant.queries[TYPES] = { entity: 'ref_item', kind: 'list', fields: ['id', 'label', 'kind'], args: { 'f.kind': 'activity_type', sort: 'label' } };
  files.tenant.queries[ACTS] = { entity: 'ref_item', kind: 'list', fields: ['id', 'label', 'kind'], args: { 'f.kind': 'activity', sort: 'label', ...(more.filter ? { filter: JSON.stringify(more.filter) } : {}) } };
  files.cedar.roles.manager.queries.push(TYPES, ACTS);
  files.tenant.commands['ref_item.create'] ??= {};
  if (!files.cedar.roles.manager.commands.includes('ref_item.create')) files.cedar.roles.manager.commands.push('ref_item.create');
  const find = (n: any, id: string): any => (Array.isArray(n) ? n.map((x) => find(x, id)).find(Boolean) : n && typeof n === 'object' ? (n.id === id ? n : Object.values(n).map((x) => find(x, id)).find(Boolean)) : undefined);
  const page0 = files.pages['page.learners'];
  const form = find(page0, 'new_form');
  for (const g of form.props.layout) g.fields = g.fields.filter((x: any) => (typeof x === 'string' ? x : x.field) !== 'site_id');
  form.props.layout[0].fields.push({ field: 'club_id', picker: { query: TYPES } }, more.words ? { field: 'club_other', show_if: more.words } : 'club_other', 'line', 'town', 'kind_text', 'act_text', { field: 'type_id', picker: { query: TYPES } }, { field: 'act_id', picker: { query: ACTS, create: { command: 'ref_item.create', field: 'label' } } }, { field: 'act_ids', picker: { query: ACTS, multiple: true } });
  // the edit form reads them back (its record query returns them)
  const edit = find(page0, 'edit_form');
  edit.props.layout[0].fields.push({ field: 'type_id', picker: { query: TYPES } }, { field: 'act_id', picker: { query: ACTS } }, { field: 'act_ids', picker: { query: ACTS, multiple: true } });
  files.tenant.queries[edit.props.record.query].fields.push('type_id', 'act_id', 'act_ids');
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
  const saved: Record<string, any> = { l5: { id: 'l5', version: 1, status: 'active', first_name: 'Ola', last_name: 'Learner', type_id: 't-sport', act_id: null, act_ids: ['a-judo', 'a-clay'] } };
  // The list reads this names wait for its promise: a slow answer.
  const slow: { when?: (filter: string) => Promise<void> | undefined } = {};
  const reads: string[] = [];
  const posts: any[] = [];
  const asked: string[] = [];
  const added: any[] = [];
  const down = { lookup: false };
  await page.route('**/v1/**', async (route) => {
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
    if (kind === 'records' && entity === 'learner' && saved[id]) return json(route, 200, { ...saved[id], _can: { edit: true } });
    if (kind === 'records' && entity === 'ref_item' && req.method() === 'POST') {
      added.push(req.postDataJSON());
      return json(route, 201, { id: 'a-new', version: 1, status: 'active', ...req.postDataJSON() });
    }
    if (kind === 'records' && entity === 'ref_item' && !id) {
      const q = (u.searchParams.get('q') ?? '').toLowerCase();
      const kind = u.searchParams.get('f.kind');
      const filter = JSON.parse(u.searchParams.get('filter') ?? '{"and":[]}');
      reads.push(JSON.stringify(filter));
      await slow.when?.(JSON.stringify(filter));
      const all = [...(more.items ?? []), ...ITEMS].filter((x) => (!kind || x.kind === kind) && x.label.toLowerCase().includes(q) && holds(filter, x));
      const from = Number(u.searchParams.get('offset') ?? 0);
      return json(route, 200, { items: all.slice(from, from + (more.page ?? 200)), total: all.length, can: { create: false } });
    }
    if (kind === 'lookups') {
      asked.push(`${u.pathname}${u.search} ${req.postData()}`);
      const items = [{ label: '1 Quay Street, 00100 Rivertown', street: '1 Quay Street', postcode: '00100', town: 'Rivertown' }];
      return down.lookup ? json(route, 500, {}) : json(route, 200, { state: 'ok', items });
    }
    if (kind === 'meta' && entity === 'ref_item') return json(route, 200, { ...meta('ref_item'), status_field: 'status' });
    if (kind === 'meta' && entity === 'learner') return json(route, 200, { ...learnerMeta(more.search ?? null, more.short), messages: { 'reason.field.missing': '{field} is required' } });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    return json(route, 200, { items: [], total: 0, can: { create: true } });
  });
  return { posts, asked, added, down, slow, reads };
}

test('ADR 035: dependants wait for their parent, follow it, and the form sends what a change clears', async ({ page }) => {
  const api = await setUp(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  await form.getByLabel('First name').fill('Gia');
  await form.getByLabel('Last name').fill('Learner');
  const [type, act, acts] = ['type_id', 'act_id', 'act_ids'].map((n) => form.locator(`#new_form-${n}`));
  const options = form.locator('.ref-options [role="option"]');
  const chips = form.locator('.mp-chip > span');
  await expect(act).toBeDisabled();
  await expect(acts).toBeDisabled();
  await expect(form.getByText('Choose first: Type')).toHaveCount(2);

  await type.click();
  await options.filter({ hasText: 'Sport' }).getByRole('button').click();
  await expect(act).toBeEnabled();
  const filled = form.locator('#new_form-kind_text');
  await expect(filled).toHaveValue('Sport S1');
  await act.click();
  await expect(options).toHaveText(['Judo', 'Yoga']);
  await options.filter({ hasText: 'Judo' }).getByRole('button').click();
  await expect(act).toHaveValue('Judo');
  for (const name of ['Judo', 'Yoga']) {
    await acts.click();
    await options.filter({ hasText: name }).getByRole('button').click();
  }
  await expect(chips).toHaveText(['Judo', 'Yoga']);

  // Another type: the one activity of it is chosen in place of the old one, and nothing of the list fits.
  await type.click();
  await options.filter({ hasText: 'Art' }).getByRole('button').click();
  await expect(act).toHaveValue('Clay');
  await expect(chips).toHaveCount(0);
  // Back: two fit again, so none is chosen for the user.
  await type.click();
  await options.filter({ hasText: 'Sport' }).getByRole('button').click();
  await expect(act).toHaveValue('');
  await filled.fill('My own words');
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => api.posts.length).toBe(1);
  expect(api.posts[0]).toMatchObject({ type_id: 't-sport', kind_text: 'My own words', act_id: null, act_ids: [] });
  expect(errors).toEqual([]);
});

/** A promise and the call that settles it. */
function gate() {
  let open!: () => void;
  const until = new Promise<void>((r) => (open = r));
  return { until, open };
}

async function newForm(page: Page) {
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  const [type, act, acts] = ['type_id', 'act_id', 'act_ids'].map((n) => form.locator(`#new_form-${n}`));
  const options = form.locator('.ref-options [role="option"]');
  const pick = async (input: typeof type, name: string) => {
    await input.click();
    await options.filter({ hasText: name }).getByRole('button').click();
  };
  return { form, type, act, acts, options, pick, chips: form.locator('.mp-chip > span') };
}

test('ADR 035: a choice made while a changed parent is still being checked is kept', async ({ page }) => {
  const api = await setUp(page);
  const { type, acts, pick, chips } = await newForm(page);
  await pick(type, 'Sport');
  await pick(acts, 'Judo');
  const g = gate();
  let asked = false;
  api.slow.when = (f) => (f.includes('a-judo') && f.includes('t-art') ? ((asked = true), g.until) : undefined);
  await pick(type, 'Art');
  await pick(acts, 'Clay');
  await expect(chips).toHaveText(['Judo', 'Clay']);
  expect(asked).toBe(true);
  g.open();
  await expect(chips).toHaveText(['Clay']);
});

test('ADR 035: while the new parent\'s choices load, the old parent\'s are not offered', async ({ page }) => {
  const api = await setUp(page);
  const { form, type, act, acts, options, pick } = await newForm(page);
  await pick(type, 'Sport');
  await pick(act, 'Judo');
  await acts.click();
  await expect(options).toHaveText(['Judo', 'Yoga']);
  await form.getByLabel('First name').click(); // closes the list
  const g = gate();
  api.slow.when = (f) => (f.includes('t-art') ? g.until : undefined);
  await pick(type, 'Art');
  for (const field of [act, acts]) {
    await field.click();
    await expect(field).toHaveAttribute('aria-expanded', 'true');
    await expect(options).toHaveCount(0);
  }
  await acts.click();
  g.open();
  await expect(options.filter({ hasText: 'Clay' }).first()).toBeVisible();
  await expect(options.filter({ hasText: /Judo|Yoga/ })).toHaveCount(0);
});

test('ADR 035: opening a record changes none of its choices', async ({ page }) => {
  const api = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?edit=l5`);
  const form = page.locator('[data-node="edit_form"]');
  const chips = form.locator('.mp-chip > span');
  await expect(chips).toHaveText(['Judo', 'Clay']); // Clay does not fit Sport: kept, for the user to see
  await page.waitForTimeout(1000); // longer than any read of the pickers
  await expect(chips).toHaveText(['Judo', 'Clay']);
  await expect(form.locator('#edit_form-act_id')).toHaveValue('');
  expect(api.reads.filter((f) => f.includes('t-sport') && f.includes('a-judo'))).toEqual([]); // no prune was asked
});

test('ADR 035: a list picker asks for more letters only until there are enough, and keeps its query\'s own filter', async ({ page }) => {
  await setUp(page, { search: { fields: ['label'], label: '{label}', min_length: 2 }, filter: { field: 'id', op: 'in', values: ['a-yoga', 'a-clay'] } });
  const { form, type, acts, options, pick } = await newForm(page);
  await pick(type, 'Sport');
  await acts.click();
  const more = form.getByText('Type at least 2 letters');
  await expect(more).toBeVisible();
  await acts.fill('yo');
  await expect(options).toHaveText(['Yoga']);
  await expect(more).toHaveCount(0);
  await acts.fill('ju'); // Judo fits the type, not the query
  await expect(options).toHaveCount(0);
});

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 035 ${name}: an address field takes a suggestion and fills the town; without the lookup it is a text field`, async ({ page }) => {
    const api = await setUp(page);
    const f = await fillForm(page, base);
    await f.box('First name').fill('Gia');
    await f.box('Last name').fill('Learner');
    const [line, town] = [f.box('Address'), f.box('Town')];
    const options = page.getByRole('option').filter({ hasText: 'Quay' });
    await line.fill('quay');
    await expect(options).toHaveText(['1 Quay Street, 00100 Rivertown']);
    await town.focus();
    await expect(options, `LOOKUP UI ${name}: the list stays open when the field is left`).toHaveCount(0);
    await line.fill('');
    await line.fill('quay');
    await expect(options).toHaveCount(1);
    api.asked.pop();
    expect(api.asked).toEqual(['/v1/lookups/address {"text":"quay"}']); // never in the address
    await (base === WEB ? options.getByRole('button') : options).click();
    await expect(line).toHaveValue('1 Quay Street');
    await expect(town, `LOOKUP UI ${name}: a suggestion fills nothing else`).toHaveValue('Rivertown');
    await expect(options).toHaveCount(0);

    api.down.lookup = true;
    await line.fill('Some farm');
    await expect.poll(() => api.asked.length).toBe(2);
    await expect(options).toHaveCount(0);
    await page.getByRole('button', { name: /save|create/i }).last().click();
    await expect.poll(() => api.posts.length).toBe(1);
    expect(api.posts[0]).toMatchObject({ line: 'Some farm', town: 'Rivertown' });
  });
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`ADR 035 ${name}: a choice fills, the same one again keeps the person's words`, async ({ page }) => {
    await setUp(page);
    const f = await fillForm(page, base);
    await f.pick('Type', 'Sport');
    await expect(f.box('Kind text'), `FILL UI ${name}: a choice fills nothing`).toHaveValue('Sport S1');
    await f.box('Kind text').fill('My own words');
    await f.pick('Type', 'Sport');
    await expect(f.box('Kind text'), `FILL UI ${name}: the same choice filled again`).toHaveValue('My own words');
    await f.pick('Type', 'Art');
    await expect(f.box('Kind text')).toHaveValue('Art A1');
  });

  test(`ADR 035 ${name}: the only option left fills too, but not over what the person writes meanwhile`, async ({ page }) => {
    const api = await setUp(page);
    const f = await fillForm(page, base);
    await f.pick('Type', 'Art');
    await expect(f.box('Activity text'), `FILL UI ${name}: an automatic choice fills nothing`).toHaveValue('Clay');
    await f.pick('Type', 'Sport');
    await f.pick('Activity', 'Judo');
    await expect(f.box('Activity text')).toHaveValue('Judo');
    // An earlier choice's copy is replaced; what is typed while the answer is on its way is not.
    const g = gate();
    api.slow.when = (x) => (x.includes('t-art') ? g.until : undefined);
    await f.pick('Type', 'Art');
    await f.box('Activity text').fill('My own words');
    g.open();
    await expect(f.box('Activity')).toHaveValue('Clay');
    await expect(f.box('Activity text'), `FILL UI ${name}: an automatic choice took the person's words`).toHaveValue('My own words');
  });
}

/** The create form by its labels: the same on both renderers. */
async function fillForm(page: Page, base: string) {
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const box = (label: string) => page.getByLabel(label, { exact: true }).and(page.locator('input'));
  const pick = async (label: string, option: string) => {
    await box(label).click();
    const row = page.getByRole('option').filter({ hasText: option });
    await (base === WEB ? row.getByRole('button') : row).click();
  };
  return { box, pick };
}

test('ADR 035: "Other" asks for its words, sends them in their own field, and a choice takes them back', async ({ page }) => {
  const api = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  await form.getByLabel('First name').fill('Gia');
  await form.getByLabel('Last name').fill('Learner');
  const [club, words] = ['club_id', 'club_other'].map((n) => form.locator(`#new_form-${n}`));
  const options = form.locator('.ref-options [role="option"]');
  const save = form.getByRole('button', { name: /save|create/i });
  await expect(words).toHaveCount(0);
  await club.click();
  await options.filter({ hasText: 'Other' }).getByRole('button').click();
  await expect(club).toHaveValue('Other');
  await save.click();
  await expect(form.getByText('Which club is required')).toBeVisible();
  expect(api.posts).toEqual([]);
  await words.fill('A club abroad');
  await club.click();
  await options.filter({ hasText: 'Art' }).getByRole('button').click();
  await expect(words).toHaveCount(0);
  await club.click();
  await options.filter({ hasText: 'Other' }).getByRole('button').click();
  await words.fill('A club at sea');
  await save.click();
  await expect.poll(() => api.posts.length).toBe(1);
  expect(api.posts[0]).toMatchObject({ club_id: null, club_other: 'A club at sea' });
});

test('ADR 035: the words of "Other" are not asked for in a field the form hides', async ({ page }) => {
  const api = await setUp(page, { words: "form.last_name != 'Quiet'" });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  await form.getByLabel('First name').fill('Gia');
  await form.getByLabel('Last name').fill('Quiet');
  await form.locator('#new_form-club_id').click();
  await form.locator('.ref-options [role="option"]').filter({ hasText: 'Other' }).getByRole('button').click();
  await expect(form.locator('#new_form-club_id')).toHaveValue('Other');
  await expect(form.locator('#new_form-club_other')).toHaveCount(0);
  await form.getByRole('button', { name: /save|create/i }).click();
  await expect.poll(() => api.posts.length).toBe(1);
  expect(api.posts[0]).not.toHaveProperty('club_other');
});

test('ADR 035: what is not in the list is added to it, once; an archived entry of that name is told', async ({ page }) => {
  const api = await setUp(page);
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  const [type, act] = ['type_id', 'act_id'].map((n) => form.locator(`#new_form-${n}`));
  const options = form.locator('.ref-options [role="option"]');
  await type.click();
  await options.filter({ hasText: 'Sport' }).getByRole('button').click();
  await act.click();
  await act.fill('judo');
  await expect(options).toHaveText(['Judo']); // the same words: nothing to add
  await act.fill('fencing');
  await options.filter({ hasText: 'Add' }).getByRole('button').click();
  await expect(form.getByText('Already in the list: Fencing')).toBeVisible();
  expect(api.added).toEqual([]);
  await act.fill('Archery');
  await options.filter({ hasText: 'Add “Archery”' }).getByRole('button').click();
  await expect.poll(() => api.added).toEqual([{ kind: 'activity', link_id: 't-sport', label: 'Archery' }]);
  await expect(options).toHaveCount(0); // chosen, so the list is closed
  await expect(act).toHaveValue('Archery');
});

test('ADR 035: an entry of that name on a later page is found, and pressing Add again while it looks adds once', async ({ page }) => {
  const water = { id: 'a-water', kind: 'activity', link_id: 't-sport', label: 'Water fencing', status: 'archived' };
  const api = await setUp(page, { items: [water], page: 1 });
  await page.goto(`${WEB}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.learners?new=1`);
  const form = page.locator('[data-node="new_form"]');
  const [type, act] = ['type_id', 'act_id'].map((n) => form.locator(`#new_form-${n}`));
  const options = form.locator('.ref-options [role="option"]');
  await type.click();
  await type.fill('sport');
  await options.filter({ hasText: 'Sport' }).getByRole('button').click();
  await act.click();
  await act.fill('fencing');
  await options.filter({ hasText: 'Add' }).getByRole('button').click();
  await expect(form.getByText('Already in the list: Fencing'), 'PICKER ADD: only the first page was read').toBeVisible();
  expect(api.added).toEqual([]);

  await act.fill('Archery');
  const add = options.filter({ hasText: 'Add “Archery”' }).getByRole('button');
  await expect(add).toBeVisible();
  const g = gate();
  api.slow.when = () => g.until;
  await add.click();
  await add.click();
  await add.press('Enter');
  g.open();
  await expect(act).toHaveValue('Archery');
  await expect(options).toHaveCount(0);
  expect(api.added, 'PICKER ADD: pressed again, added again').toHaveLength(1);
});

test('ADR 035: an address field names its hint', async ({ page }) => {
  await setUp(page, { short: true });
  const f = await fillForm(page, WEB);
  await expect(page.locator('#new_form-line-hint')).toContainText('only the first 2 letters are kept');
  await expect(f.box('Address'), 'LOOKUP UI web: the hint is not named').toHaveAttribute('aria-describedby', 'new_form-line-hint');
});
