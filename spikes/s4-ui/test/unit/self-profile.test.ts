// G89: the UI runtime follows the kernel's self edit and "my profile". `self: 'true'` in a query's args reaches the
// server on list, count, export and one-record reads; an edit form whose every field the record's own person may change
// (`access.self_update`, marked by the compiler) is enabled on the row's `_can.self_update` and sends only those fields
// as a plain update.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createRecordsApi, formWrite, writeBody, writeFields } from '@s4/runtime';
import { loadRecordContracts } from '../../compiler/src/load.ts';
import { selfUpdateOf } from '../../compiler/src/compile.ts';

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
  assert.deepEqual(writeBody(null, 'individual.update', 'edit', writeFields(self, 'self', shown), values), { first_name: 'Tea', phone: '0600', version: 3 }, 'SELF EDIT SENDS only its fields');
  assert.deepEqual(writeFields(self, 'full', shown), shown);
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
    return hit.self_update;
  };
  assert.deepEqual(compiled(['first_name', 'phone']), OWN, 'COMPILED FORM CARRIES self_update');
  assert.equal(compiled(['first_name', 'email']), undefined);
});
