// G89: the UI runtime follows the kernel's self edit and "my profile". `self: 'true'` in a query's args reaches the
// server on list, count, export and one-record reads; an edit form whose every field the record's own person may change
// (`access.self_update`, marked by the compiler) is enabled on the row's `_can.self_update` and sends only those fields
// as a plain update.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, drawnValues, formWrite, savedAsIs, sentBody, shutFields, shutStates, unanswered, writeBody, writeFields } from '@s4/runtime';
import { loadRecordContracts } from '../../compiler/src/load.ts';
import { selfAnswersOf, selfUpdateOf } from '../../compiler/src/compile.ts';

// The tutoring pack's `access.self_update`: what a person changes on their own record.
const OWN = ['first_name', 'last_name', 'phone', 'time_zone', 'share_phone', 'share_email'];
const FIELDS = ['id', 'first_name', 'last_name', 'phone', 'version'];
const tenant = {
  tenant: 't',
  commands: [],
  queries: {
    mine: { entity: 'individual', kind: 'list', fields: FIELDS, args: { self: 'true' } },
    mine_count: { entity: 'individual', kind: 'count', fields: ['count'] },
    one: { entity: 'individual', kind: 'one', fields: FIELDS },
    people: { entity: 'individual', kind: 'list', fields: FIELDS },
  },
} as any;

/** Runs `f` with fetch answering `body` and returns every URL asked. */
async function urls(body: unknown, f: (api: ReturnType<typeof createRecordsApi>) => Promise<unknown>): Promise<string[]> {
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response(JSON.stringify(body)))) as any;
  try {
    await f(createRecordsApi(tenant, ['tutor'], 'http://api.test', 't'));
  } finally {
    globalThis.fetch = real;
  }
  return sent;
}

test('G89 self=true reaches the server on list, count, export and one-record reads, and only when asked', async () => {
  const list = { items: [], total: 0, can: {} };
  assert.deepEqual(await urls(list, (a) => a.query('mine')), ['http://api.test/v1/records/individual?self=true'], 'SELF PASSES THROUGH the list');
  assert.deepEqual(await urls({ total: 1 }, (a) => a.query('mine_count', { self: 'true' })), ['http://api.test/v1/records/individual/count?self=true']);
  assert.deepEqual(await urls({ id: 'p1', _can: {} }, (a) => a.query('one', { id: 'p1', self: 'true' })), ['http://api.test/v1/records/individual/p1?self=true'], 'SELF PASSES THROUGH the one-record read');
  assert.deepEqual(await urls({ id: 'p1', _can: {} }, (a) => a.query('one', { id: 'p1' })), ['http://api.test/v1/records/individual/p1']);
  assert.deepEqual(await urls(list, (a) => a.query('people')), ['http://api.test/v1/records/individual?']);
  const exp = createRecordsApi(tenant, ['tutor'], 'http://api.test', 't').exportUrl('people', { self: 'true', offset: '20' });
  assert.equal(exp.url, 'http://api.test/v1/records/individual/export.csv?self=true', 'SELF PASSES THROUGH the export');
  const fr = createRecordsApi(tenant, ['tutor'], 'http://api.test', 't', { locale: 'fr' }).exportUrl('people', {});
  assert.equal(new URL(fr.url).searchParams.get('locale'), 'fr', 'G-PCW-38: THE EXPORT ASKS FOR THE READER LANGUAGE');
});

test('G89 a self-edit form is enabled on _can.self_update and sends only its fields, as a plain update', async () => {
  // a list row as the server answers it: the person may not edit the row, but may change their own fields
  const real = globalThis.fetch;
  globalThis.fetch = (async () => new Response(JSON.stringify({ items: [{ id: 'p1', first_name: 'Tia', version: 3, _can: { edit: false, self_update: true } }], total: 1, can: {} }))) as any;
  let row: any;
  try {
    row = (await createRecordsApi(tenant, ['tutor'], 'http://api.test', 't').query('mine')).rows[0];
  } finally {
    globalThis.fetch = real;
  }
  assert.deepEqual(row.can, { 'individual.update': false, 'individual.self_update': true });
  const self = { entity: 'individual', mode: 'edit', command: 'individual.update', self_update: ['first_name', 'last_name', 'phone'] };
  assert.equal(formWrite(self, row), 'self', 'SELF EDIT ENABLED on the row flag');
  // without the compiler's mark the form needs `edit`, as before; another command never rides on the self flag
  assert.equal(formWrite({ ...self, self_update: undefined }, row), null);
  assert.equal(formWrite({ ...self, command: 'individual.archive' }, row), null);
  assert.equal(formWrite(self, { can: { 'individual.self_update': false } }), null, 'no flag, no form');
  assert.equal(formWrite(self, { can: { 'individual.update': true } }), 'full', 'staff who may edit write as before');
  assert.equal(formWrite({ ...self, mode: 'create' }, undefined), 'full');
  // only the self fields go out, with the version read
  const shown = ['first_name', 'phone', 'email'];
  const values = { first_name: 'Tea', phone: '0600', email: 'x@example.test', version: 3 };
  assert.deepEqual(writeBody(null, 'individual.update', 'edit', writeFields(self, 'self', shown, row), values), { first_name: 'Tea', phone: '0600', version: 3 }, 'SELF EDIT SENDS only its fields');
  assert.deepEqual(writeFields(self, 'full', shown, row), shown);
});

test('G89 the compiler marks an edit form of the person\'s own fields, from the blueprint, and no other', () => {
  const rc = loadRecordContracts().individual;
  assert.deepEqual(rc.self_update, OWN, 'the tutoring pack\'s access.self_update');
  const form = (fields: string[], extra: Record<string, unknown> = {}) => ({ entity: 'individual', mode: 'edit', command: 'individual.update', layout: [{ fields: [fields[0], ...fields.slice(1).map((f) => ({ field: f }))] }], ...extra });
  assert.deepEqual(selfUpdateOf(rc, form(['first_name', 'phone'])), OWN, 'COMPILER MARKS a self-edit form');
  assert.equal(selfUpdateOf(rc, form(['first_name', 'email'])), undefined, 'a field the person may not change');
  assert.equal(selfUpdateOf(rc, form(['first_name', 'city'])), undefined, 'SELF UNTIL: a field that is theirs for a while only');
  assert.equal(selfUpdateOf(rc, form(['first_name'], { values: { site_id: 'params.site' } })), undefined, 'a fixed field the person may not change');
  assert.equal(selfUpdateOf(rc, form(['first_name'], { mode: 'create' })), undefined);
  assert.equal(selfUpdateOf(rc, form(['first_name'], { command: 'individual.archive' })), undefined);
  assert.equal(selfUpdateOf(loadRecordContracts().learner, { ...form(['first_name']), entity: 'learner', command: 'learner.update' }), undefined, 'no self_update declared');
});

const ANSWERS = ['first_name', 'city', 'address_line'];
const asks = { entity: 'individual', mode: 'edit', command: 'individual.update', self_answers: { own: ['first_name'], answers: ['city', 'address_line'] } };
const flags = (self_update: boolean, self_answers: boolean, edit = false) => ({ can: { 'individual.update': edit, 'individual.self_update': self_update, 'individual.self_answers': self_answers } });

test('a form that asks a person their answers opens each kind of field by its own flag', () => {
  const open = (row: ReturnType<typeof flags>) => {
    const write = formWrite(asks, row);
    return [write, writeFields(asks, write, ANSWERS, row), shutFields(asks, write, ANSWERS, row)];
  };
  const own = { ...asks, self_answers: { own: ['first_name'], answers: [] } };
  assert.equal(formWrite(own, flags(true, false)), 'self', 'OWN FIELDS BY THEIR FLAG');
  assert.deepEqual(open(flags(true, true)), ['self', ANSWERS, []], 'SELF ANSWERS OPEN before the file is validated');
  assert.deepEqual(open(flags(true, false)), ['self', ['first_name'], ['city', 'address_line']], 'SELF ANSWERS SHUT once it is');
  assert.deepEqual(open(flags(false, true)), ['self', ['city', 'address_line'], ['first_name']], 'the answers alone are open');
  assert.equal(formWrite(asks, flags(false, false)), null, 'neither flag, no form');
  assert.deepEqual(open(flags(false, false, true)), ['full', ANSWERS, []], 'staff who may edit write every field');
  const row = { ...flags(true, true), first_name: 'Tia', city: 'Oakridge', address_line: null };
  const sent = (city: string, stored: string) => writeFields(asks, 'self', ANSWERS, row, { values: { first_name: 'Tia', city, address_line: '' }, stored: { city: stored, address_line: null } });
  assert.deepEqual(sent('Elmwood', 'Oakridge'), ['first_name', 'city'], 'ONLY A CHANGED ANSWER GOES');
  assert.deepEqual(sent('Oakridge', 'Elmwood'), ['first_name', 'city'], 'SAVED VALUE COUNTS: an answer put back after a save is a change');
  const answers = { ...asks, self_answers: { own: [], answers: ['city'] } };
  assert.deepEqual(shutFields(answers, null, ['city'], flags(true, false)), ['city'], 'A SHUT FORM LOCKS ITS ANSWERS');
  assert.deepEqual(shutFields(answers, null, ['city'], undefined), [], 'nothing is locked while the record is on its way');
  assert.equal(formWrite(answers, flags(true, false)), null, 'ANSWERS ALONE SHUT: nothing of the form is theirs any more');
  assert.equal(formWrite({ ...asks, command: 'individual.archive' }, flags(true, true)), null, 'another command never rides on the flags');
  assert.equal(formWrite({ ...asks, mode: 'create' }, undefined), 'full');
});

test('a self edit that changes no answer writes nothing: it holds what the form holds, and asks what is required', () => {
  const holds = { id: 'p1', city: 'Oakridge', version: 4 };
  assert.deepEqual(savedAsIs(asks, { version: 4 }, holds, []), { ok: true, record: holds }, 'NOTHING CHANGED, no write');
  const refused = savedAsIs(asks, { version: 4 }, holds, ['city']);
  assert.deepEqual(refused && !refused.ok && refused.errors, [{ code: 'form.field_required', params: { field: 'city' } }], 'NOTHING GIVEN IS ASKED FOR');
  assert.equal(savedAsIs(asks, { first_name: 'Tia', version: 4 }, holds, ['city']), null, 'a write is the server\'s to judge, whatever is still empty');
  assert.equal(savedAsIs({ entity: 'individual', mode: 'edit', command: 'individual.update' }, { version: 4 }, holds, []), null, 'any other form asks the server');
  const free = { visible: true, required: true, read_only: false, sent: true };
  const states = { city: free, first_name: free, sector: { ...free, read_only: true }, phone: { ...free, required: false } };
  assert.deepEqual(unanswered(null, ['city', 'first_name', 'sector', 'phone', 'email'], states, { city: '', first_name: 'Tia' }), ['city'], 'required, open and empty');
});

test('a field shut to the person is drawn as stored and never sent, whatever a form rule says of it', () => {
  const free = { visible: true, required: true, read_only: false, sent: true };
  const states = shutStates({ city: free, first_name: free, sector: { ...free, visible: false } }, ['city', 'sector', 'address_line'], { city: 'Oakridge' });
  assert.deepEqual(states.first_name, free, 'an open field keeps its rules');
  assert.deepEqual(states.city, { visible: true, required: false, read_only: true, sent: false, stored: 'Oakridge' }, 'SHUT FIELD LOCKED');
  assert.equal(states.sector.visible, false, 'a field a rule hides stays hidden');
  assert.deepEqual(drawnValues({ city: 'typed' }, states).city, 'Oakridge');
  assert.deepEqual(sentBody({ city: 'typed', first_name: 'Tea', address_line: 'x' }, states), { first_name: 'Tea' });
});

test('the compiler tells which fields of a form are the person\'s answers, by a mark of its own', () => {
  const rc = loadRecordContracts().individual;
  assert.ok(rc.self_answers.includes('city') && !rc.self_answers.includes('phone'), 'the tutoring pack\'s until');
  const form = (fields: string[], extra: Record<string, unknown> = {}) => ({ entity: 'individual', mode: 'edit', command: 'individual.update', layout: [{ fields }], ...extra });
  assert.deepEqual(selfAnswersOf(rc, form(['first_name', 'city'])), { own: ['first_name'], answers: ['city'] }, 'COMPILER MARKS the answers');
  assert.deepEqual(selfAnswersOf(rc, form(['city'])), { own: [], answers: ['city'] });
  assert.equal(selfAnswersOf(rc, form(['first_name'])), undefined, 'no answer asked: the older mark says it');
  assert.equal(selfAnswersOf(rc, form(['city', 'email'])), undefined, 'ONE FIELD OF STAFF keeps the form theirs');
  assert.equal(selfAnswersOf(rc, form(['city'], { values: { site_id: 'params.site' } })), undefined, 'a fixed field the person may not change');
  assert.equal(selfAnswersOf(rc, form(['city'], { mode: 'create' })), undefined);
  assert.equal(selfAnswersOf(rc, form(['city'], { command: 'individual.archive' })), undefined);
  assert.equal(selfAnswersOf(loadRecordContracts().learner, { ...form(['first_name']), entity: 'learner', command: 'learner.update' }), undefined);
});

test('G89 a compiled "my profile" form carries the person\'s own fields', async () => {
  const { buildBundle, compileScreen, loadTenant } = await import('@s4/compiler');
  const { core } = await import('./helpers.ts');
  const { slotForm } = await import('../minutes-fixture.ts');
  const compiled = (fields: string[]) => {
    const files: any = structuredClone(loadTenant('oakridge-tutoring'));
    files.tenant.queries['q.individual.mine'] = { entity: 'individual', kind: 'one', fields: ['id', ...fields], params: { id: 'string' }, args: { self: 'true' } };
    files.tenant.commands = [...new Set([...(files.tenant.commands ?? []), 'individual.update'])];
    const r = files.cedar.roles.coordinator;
    r.queries = [...new Set([...r.queries, 'q.individual.mine'])];
    r.commands = [...new Set([...r.commands, 'individual.update'])];
    const form = slotForm(files);
    form.props = { ...form.props, entity: 'individual', command: 'individual.update', record: { query: 'q.individual.mine', args: { id: 'params.edit' } }, layout: [{ fields }] };
    delete form.props.values;
    const { bundle, errors } = buildBundle(core, files);
    assert.deepEqual(errors, []);
    const client = core.clients.find((c: any) => c.id === 'web-1')!;
    const doc = compileScreen(bundle, { roles: ['coordinator'], size: 'md' as any, client, locale: 'en', route: 'page.learners' }).doc;
    let hit: any = null;
    const visit = (x: any) => {
      if (hit || !x || typeof x !== 'object') return;
      if (Array.isArray(x)) return x.forEach(visit);
      if (x.props?.entity === 'individual' && x.props?.command === 'individual.update') hit = x.props;
      Object.values(x).forEach(visit);
    };
    visit(doc);
    assert.ok(hit, 'the form is compiled');
    return hit;
  };
  assert.deepEqual(compiled(['first_name', 'phone']).self_update, OWN, 'COMPILED FORM CARRIES self_update');
  assert.equal(compiled(['first_name', 'email']).self_update, undefined);
  const asked = compiled(['first_name', 'city']);
  assert.deepEqual(asked.self_answers, { own: ['first_name'], answers: ['city'] }, 'COMPILED FORM CARRIES self_answers');
  // an app that knows the older mark alone would save the name and leave the answer out: it keeps the form shut
  assert.equal(asked.self_update, undefined, 'OLDER APP KEEPS IT SHUT');
});
