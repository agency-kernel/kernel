// People pickers (G16, renderer half of kernel c2be527): a uuid person field with no ref (a learner's `person_id`, a
// pair's provider and beneficiary) is picked from the people directory and sends the chosen person's link field
// (`actor_id`, the user id the pack names people by), never the directory's own id (lesson ia-1). The directory query
// returns the link field and asks the kernel for linked people only (`is_not_empty.actor_id`); the validator refuses a
// people picker whose query could send nothing, and the access walk treats its query like any other picker's.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildBundle, compileScreen, loadTenant, validateBundle } from '@s4/compiler';
import { createRecordsApi, peopleDirectory, presentOf, routeTransport } from '@s4/runtime';
import { fixtureTransport, PEOPLE_ENTITY, queryOfUrl } from '../people-fixture.ts';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
/** The directory query a people picker reads: linked learners, by name. */
const LINKED = 'q.people.linked_learners';
const client = core.clients.find((c) => c.id === 'web-1')!;

/** Declares the linked-learners query (granted to `roles`) and picks the learner create form's `person_id` from it. */
function addPersonPicker(files: any, roles: string[] = ['manager', 'coordinator']) {
  files.tenant.queries[LINKED] = {
    entity: PEOPLE_ENTITY,
    kind: 'directory',
    fields: ['id', 'display_name', 'actor_id'],
    args: { 'f.kind': 'learner', 'f.status': 'active', 'is_not_empty.actor_id': 'true', sort: 'display_name' },
  };
  for (const role of roles) {
    const r = files.cedar.roles[role];
    if (r) r.queries = [...new Set([...r.queries, LINKED])];
  }
  formOf(files).props.layout[0].fields.push({ field: 'person_id', picker: { query: LINKED, send: 'actor_id' } });
  return files;
}
/** The learner create form of the learners page (`new_form`). */
function formOf(files: any): any {
  let hit: any = null;
  const visit = (x: any) => {
    if (hit || !x || typeof x !== 'object') return;
    if (Array.isArray(x)) return x.forEach(visit);
    if (x.type === 'block' && x.id === 'new_form') hit = x;
    Object.values(x).forEach(visit);
  };
  visit(files.pages['page.learners']);
  assert.ok(hit, 'the learners page has its create form');
  return hit;
}
const personField = (files: any) => formOf(files).props.layout[0].fields.find((fl: any) => fl?.field === 'person_id');
const errorsOf = (mutate: (files: any) => void) => bundleFor(TENANT, (f) => (addPersonPicker(f), mutate(f))).errors;
/** Asserts that `mutate` (on top of the people picker) is refused with `code` naming `field`, saying `why`. */
function refused(mutate: (files: any) => void, code: string, field: string, why: string) {
  const errs = errorsOf(mutate);
  assert.ok(errs.some((e) => e.code === code && e.params.field === field), `${why}: expected ${code} on ${field}, got ${JSON.stringify(errs)}`);
}

test('a people picker on a uuid person field is valid: a directory query returning and requiring the link field', () => {
  assert.deepEqual(errorsOf(() => {}), [], 'the people picker on person_id is clean');
  const { bundle } = bundleFor(TENANT, (f) => addPersonPicker(f));
  const doc = compileScreen(bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route: 'page.learners' }).doc as any;
  const fields = JSON.stringify(doc);
  assert.ok(fields.includes(`"picker":{"query":"${LINKED}","send":"actor_id"}`), 'the compiled form keeps the people picker and what it sends');
});

test('the validator refuses a people picker that could send something other than a linked person', () => {
  // without `send`, a field with no ref takes no picker (as before)
  refused((f) => delete personField(f).picker.send, 'ui.form.picker_not_a_ref', 'person_id', 'a picker with no send on a field with no ref');
  // the query must return the field the picker sends (and the person's id and name)
  refused((f) => (f.tenant.queries[LINKED].fields = ['id', 'display_name']), 'ui.form.picker_missing_field', 'actor_id', 'a people picker whose query does not return actor_id');
  refused((f) => (f.tenant.queries[LINKED].fields = ['id', 'actor_id']), 'ui.form.picker_missing_field', 'display_name', 'a people picker whose query does not return the name');
  // ... and ask for linked people only: an unlinked person would send nothing
  refused((f) => delete f.tenant.queries[LINKED].args['is_not_empty.actor_id'], 'ui.form.picker_send_may_be_empty', 'actor_id', 'a people picker whose query lists unlinked people');
  // it sends a link field, never the directory's own id (lesson ia-1)
  refused((f) => (personField(f).picker.create = { command: 'individual.create', field: 'first_name' }), 'ui.form.picker_bad_create', 'person_id', 'a people picker that adds a person');
  refused((f) => (personField(f).picker.send = 'id'), 'ui.form.picker_bad_send', 'person_id', 'a people picker sending the directory id');
  // it reads a directory query, not a records list
  refused((f) => (personField(f).picker.query = 'q.cohorts.list'), 'ui.form.picker_wrong_query', 'person_id', 'a people picker on a records list');
  // it is for uuid fields: a text field takes no picker
  refused((f) => formOf(f).props.layout[0].fields.push({ field: 'email', picker: { query: LINKED, send: 'actor_id' } }), 'ui.form.picker_not_a_ref', 'email', 'a people picker on a text field');
  // a reference picker sends the target's id: it declares nothing else to send
  refused((f) => (formOf(f).props.layout[1].fields[0].picker.send = 'actor_id'), 'ui.form.picker_bad_send', 'site_id', 'a reference picker declaring a send field');
});

test('a directory query may require a field to be non-empty, only "true" and only where the kernel offers is_not_empty', () => {
  refused((f) => (f.tenant.queries[LINKED].args['is_not_empty.actor_id'] = 'false'), 'ui.query.not_filterable', 'actor_id', 'is_not_empty with a value other than true');
  // first_name is not a filter of the people list, kind is but is never empty (no is_not_empty operator)
  refused((f) => (f.tenant.queries[LINKED].args['is_not_empty.first_name'] = 'true'), 'ui.query.not_filterable', 'first_name', 'is_not_empty on first_name, which the list does not filter');
  // drift: the list stops filtering actor_id while its operator table still offers is_not_empty
  const drifted = structuredClone(core);
  drifted.records[PEOPLE_ENTITY].list.filter = drifted.records[PEOPLE_ENTITY].list.filter.filter((x: string) => x !== 'actor_id');
  assert.ok((drifted.records[PEOPLE_ENTITY].operators.actor_id ?? []).includes('is_not_empty'), 'the operator table still offers is_not_empty on actor_id');
  const { bundle } = buildBundle(drifted, addPersonPicker(structuredClone(loadTenant(TENANT))));
  const errs = validateBundle(bundle);
  assert.ok(errs.some((e) => e.code === 'ui.query.not_filterable' && e.params.field === 'actor_id'), `is_not_empty on a field the list does not filter: ${JSON.stringify(errs)}`);
  refused((f) => (f.tenant.queries[LINKED].args['is_not_empty.kind'] = 'true'), 'ui.query.not_filterable', 'kind', 'is_not_empty on a field the kernel never finds empty');
});

test('the access walk treats a people picker query like any picker: a role that may not read it gets neither the picker nor the query', () => {
  // the create form is a manager's: once with the query granted to managers, once granted to nobody
  const doc = (roles: string[]) => JSON.stringify(compileScreen(bundleFor(TENANT, (f) => addPersonPicker(f, roles)).bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route: 'page.learners' }).doc);
  const allowed = doc(['manager']);
  const denied = doc([]);
  assert.ok(allowed.includes(LINKED), 'a reader of the linked learners gets the people picker');
  assert.ok(!denied.includes('person_id') && denied.includes('new_form'), 'the walk drops the field with its denied picker (essential), as for a reference picker; the form stays');
  assert.ok(!denied.includes(LINKED), 'a role denied the linked learners query never sees it');
  // pickers search on interaction: each query counts against the lazy query budget, people pickers included; one
  // query several pickers name counts once (G-PCC-LAZY-PICKERS)
  const p = (f: any) => personField(f);
  const errs = errorsOf((f) => {
    const field = p(f);
    const q = field.picker.query;
    const names = Array.from({ length: 7 }, (_, i) => `${q}_${i}`);
    for (const n of names) f.tenant.queries[n] = structuredClone(f.tenant.queries[q]);
    formOf(f).props.layout.push({ fields: names.map((n) => ({ ...field, picker: { ...field.picker, query: n } })) });
  });
  assert.ok(errs.some((e) => e.code === 'ui.limit.lazy_queries'), 'seven more people pickers on seven queries exceed the lazy query budget');
  const same = errorsOf((f) => formOf(f).props.layout.push({ fields: Array.from({ length: 7 }, () => ({ ...p(f) })) }));
  assert.ok(!same.some((e) => e.code === 'ui.limit.lazy_queries'), 'seven people pickers on one query count once');
});

test('the directory read asks the kernel for linked people only and returns their link field', async () => {
  assert.deepEqual(presentOf({ 'is_not_empty.actor_id': 'true', 'is_not_empty.x': 'no', 'f.kind': 'learner' }), ['actor_id']);
  // the route: one typed filter term next to the equality filters
  const sent: string[] = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = (async (url: string) => (sent.push(url), new Response(JSON.stringify({ items: [] }), { status: 200 }))) as any;
  try {
    await peopleDirectory('http://api.test', 't', { entity: PEOPLE_ENTITY, filters: { kind: 'learner' }, present: ['actor_id'], q: 'gi' }, routeTransport);
  } finally {
    globalThis.fetch = realFetch;
  }
  const params = new URL(sent[0]).searchParams;
  assert.equal(params.get('filter'), JSON.stringify({ and: [{ field: 'actor_id', op: 'is_not_empty' }] }), 'the route sends is_not_empty on actor_id');
  assert.equal(params.get('f.kind'), 'learner');
  assert.deepEqual(queryOfUrl(PEOPLE_ENTITY, params).present, ['actor_id']);
  // the records API runs the query's own filter: only linked learners, each with the id it sends
  const { bundle } = bundleFor(TENANT, (f) => addPersonPicker(f));
  const api = createRecordsApi({ ...bundle.files.tenant, cedar: bundle.files.cedar } as any, ['manager'], 'http://api.test', 't', { directoryTransport: fixtureTransport });
  const r = await api.query(LINKED, {});
  assert.equal(r.error, undefined);
  assert.deepEqual(
    r.rows.map((x: any) => [x.display_name, x.actor_id]),
    [
      ['Finn Learner', '00000000-0000-4000-8000-0000000bc001'],
      ['Gia Learner', '00000000-0000-4000-8000-0000000bc002'],
    ],
    'only linked learners, with their actor_id (Hal has none)',
  );
  // a reader cannot widen it: the query's own non-empty filter wins over what the reader asks
  const wide = await api.query(LINKED, { 'is_not_empty.actor_id': 'false' });
  assert.ok(wide.rows.every((x: any) => typeof x.actor_id === 'string'), 'a reader asking for unlinked people still gets linked ones only');
});
