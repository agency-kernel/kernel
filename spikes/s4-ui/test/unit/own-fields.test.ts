// ADR 038 in the runtime: a tenant's fields are taken apart when they arrive and put together when they are sent.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cardColumns, changedOwn, fitting, flattened, formWrite, nested, savedOver, tenantDetail, tenantForm, tenantTable, withTenantFields, writeFields, type EntityMeta } from '@s4/runtime';
import { TableProps } from '@s4/schema';

const own = { name: 'x.badge', code: 'badge', type: 'text', label: 'Badge', required: false, rules: {}, options: [] };
const meta = withTenantFields({ entity: 'learner', label: 'Learner', fields: [], states: [], commands: {}, own_fields: [own] } as unknown as EntityMeta);
const form = { entity: 'learner', mode: 'edit', command: 'learner.update', layout: [{ fields: ['name'] }], own_fields: { group: 'More' } };
const can = { 'learner.update': true };

test('a record is flattened and a write nested; one without such fields is the same object', () => {
  assert.deepEqual(flattened({ id: '1', x: { a: 1, ok: true } }), { id: '1', x: { a: 1, ok: true }, 'x.a': 1, 'x.ok': true });
  assert.deepEqual(nested({ name: 'n', 'x.a': '', 'x.b': 2 }), { name: 'n', x: { a: null, b: 2 } });
  const plain = { name: 'n' };
  assert.equal(nested(plain), plain);
  assert.equal(flattened(plain), plain);
});

test('a form that does not ask for them, waits for its record or is a self edit of none given to the person shows none', () => {
  const row = { id: '1', 'x.badge': null, can };
  assert.deepEqual(tenantForm(form, meta, row).p.layout.at(-1), { group: 'More', fields: ['x.badge'] });
  const none = (p: any, r: any) => assert.equal(tenantForm(p, meta, r).p.layout.length, 1);
  none({ ...form, own_fields: undefined }, row);
  none(form, undefined);
  none(form, { id: '1', can });
  none({ ...form, self_update: ['name'] }, { ...row, can: { 'learner.self_update': true } });
  assert.equal(tenantForm({ ...form, mode: 'create', command: 'learner.create' }, meta, undefined).p.layout.length, 2);
  assert.equal(tenantDetail({ sections: [], own_fields: { label: 'More' } }, meta, { id: '1' }).p.sections!.length, 0);
});

test('a self edit shows the fields given to the person, and sends them with their own', () => {
  const m = withTenantFields({ entity: 'learner', label: 'Learner', fields: [], states: [], commands: {}, own_fields: [own, { ...own, name: 'x.share', code: 'share', by_person: true }] } as unknown as EntityMeta);
  const mine = { id: '1', 'x.badge': 'b', 'x.share': 's', can: { 'learner.self_update': true } };
  const self = { ...form, self_update: ['name'] };
  const at = (p: any, row: any) => { const r = tenantForm(p, m, row).p as any; return { shown: r.layout.at(-1).fields, sent: writeFields(r, formWrite(r, row), ['name', 'x.badge', 'x.share'], row) }; };
  assert.deepEqual(at(self, mine), { shown: ['x.share'], sent: ['name', 'x.share'] }, 'NOT THEIRS ALONE');
  assert.deepEqual(at({ ...form, self_answers: { own: ['name'], answers: ['city'] } }, mine), { shown: ['x.share'], sent: ['name', 'x.share'] });
  // answers alone that close at a step: the record itself is not theirs to change, nor is an added field
  const closed = { ...mine, can: { 'learner.self_answers': true } };
  assert.equal(tenantForm({ ...form, self_answers: { own: ['name'], answers: ['city'] } }, m, closed).p.layout.length, 1, 'SHOWN WITHOUT THE RIGHT');
  // a form of answers alone, once they have closed: the added field is still theirs
  const only = { ...form, self_answers: { own: [], answers: ['name'] } };
  assert.deepEqual(at(only, { ...mine, can: { 'learner.self_update': true, 'learner.self_answers': false } }), { shown: ['x.share'], sent: ['x.share'] }, 'GONE WITH THE ANSWERS');
  // a form that is no self edit stays closed to them
  assert.equal(tenantForm(form, m, mine).p.layout.length, 1, 'A FORM OF STAFF OPENS');
  // staff see and send both
  assert.deepEqual(at(self, { ...mine, can }), { shown: ['x.badge', 'x.share'], sent: ['name', 'x.badge', 'x.share'] });
});

test('an edit sends the fields that differ from what is stored; a create all it holds', () => {
  const x = { badge: null, fee: '1.0000', shades: ['a'] };
  const body = { name: 'n', version: 3, 'x.badge': '', 'x.fee': '1.0000', 'x.shades': ['a'] };
  assert.deepEqual(changedOwn(body, 'edit', { x }), { name: 'n', version: 3 }, 'UNCHANGED SENT');
  assert.deepEqual(changedOwn({ ...body, 'x.fee': '', 'x.shades': ['a', 'b'] }, 'edit', { x }), { name: 'n', version: 3, 'x.fee': '', 'x.shades': ['a', 'b'] });
  assert.equal(changedOwn(body, 'create', { x }), body);
  assert.equal(changedOwn(body, 'edit', {}), body, 'nothing known to be stored: all is sent');
});

test('a form that stays after its save compares with what it saved: a value put back is a change', () => {
  const after = savedOver({ 'x.badge': 'B1', version: 3, x: { badge: 'B1' } }, { version: 4, x: { badge: 'B2' } });
  assert.equal(after.version, 4);
  assert.deepEqual(changedOwn({ 'x.badge': 'B1' }, 'edit', after), { 'x.badge': 'B1' }, 'PUT BACK, NOT SENT');
});

test('a retired choice is offered only where the record holds it', () => {
  const colour = { ...own, name: 'x.colour', type: 'choice', options: [{ value: 'red', label: 'Red', retired: false }, { value: 'old', label: 'Old', retired: true }] };
  const m = withTenantFields({ entity: 'learner', label: 'Learner', fields: [], states: [], commands: {}, own_fields: [colour] } as unknown as EntityMeta);
  const offered = (v: string) => tenantForm(form, m, { id: '1', 'x.colour': v, can }).meta!.fields[0].options.map((o) => o.value);
  assert.deepEqual(offered('red'), ['red'], 'RETIRED CHOICE OFFERED');
  assert.deepEqual(offered('old'), ['red', 'old']);
});

test('a list that asks for them shows the first ones after its own columns, and in its file', () => {
  const many = Array.from({ length: 30 }, (_, i) => ({ ...own, name: `x.f${i}`, type: i ? 'text' : 'date' }));
  const m = withTenantFields({ entity: 'learner', label: 'Learner', fields: [{ name: 'name' }], states: [], commands: {}, own_fields: many } as unknown as EntityMeta);
  const list = { columns: ['name'], own_fields: {} };
  const names = (p: any) => tenantTable(p, m).columns.map((c: any) => (typeof c === 'string' ? c : c.field));
  assert.deepEqual(tenantTable({ ...list, own_fields: { max: 1 } }, m).columns, ['name', { field: 'x.f0', priority: 9, tenant: true, format: 'date-numeric' }]);
  assert.deepEqual(names(list), ['name', 'x.f0', 'x.f1', 'x.f2', 'x.f3', 'x.f4', 'x.f5'], 'six unless it says');
  assert.equal(names({ ...list, columns: Array.from({ length: 22 }, (_, i) => `c${i}`) }).length, 24, 'OWN COLUMNS PAST THE MOST A LIST HAS');
  assert.equal(names({ ...list, columns: Array.from({ length: 24 }, (_, i) => `c${i}`) }).length, 24);
  assert.deepEqual(tenantTable({ ...list, own_fields: { max: 1 }, export: { fields: ['name', 'kind'] } }, m).export!.fields, ['name', 'kind', 'x.f0']);
  const plain = { columns: ['name'] };
  assert.equal(tenantTable(plain, m), plain, 'a list that does not ask');
  assert.equal(tenantTable(list, null), list, 'before the metadata is here');
  assert.equal(tenantTable(list, { ...m, fields: [] }), list, 'none to read');
});

test('the schema takes one to twelve of them', () => {
  const asks = (own_fields: unknown) => TableProps.safeParse({ query: 'q.a', columns: ['name'], own_fields }).success;
  assert.ok(asks({}) && asks({ max: 1 }) && asks({ max: 12 }));
  assert.ok(!asks({ max: 0 }) && !asks({ max: 13 }) && !asks({ label: 'x' }));
});

test('a card made from the columns leaves them out; a narrow native list drops them, the last first', () => {
  const x = (n: string) => ({ field: `x.${n}`, tenant: true });
  const [a, b] = [x('a'), x('b')];
  const cols = ['name', { field: 'kind' }, a, b];
  assert.deepEqual(cardColumns(cols), ['name', { field: 'kind' }], 'UNLABELLED ON A CARD');
  assert.deepEqual(cardColumns([a, b]), [a, b], 'a view of these alone');
  assert.deepEqual(fitting(cols, 480, 1), cols);
  assert.deepEqual(fitting(cols, 479, 1), ['name', { field: 'kind' }, a], 'TOO NARROW AND KEPT');
  assert.deepEqual(fitting(cols, 100, 1), ['name', { field: 'kind' }], 'only the tenant\'s give way');
  assert.deepEqual(fitting([a, b], 50, 1), [a], 'never an empty list');
});
