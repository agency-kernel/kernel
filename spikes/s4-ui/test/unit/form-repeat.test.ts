// One form per related record (ADR 033 decision 23): a form inside a repeat reads its row, is named after it, never
// leaves the page on a save, and says whether its own write went through.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { createLocked, domId, drawnRows, formKey, savedText, type HeldRows } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const EDIT = { entity: 'learner', mode: 'edit', command: 'learner.update', item_title: 'last_name', args: { id: 'item.id' }, record: { query: 'q.learner.one', args: { id: 'item.id' } }, layout: [{ fields: ['level', 'notes'] }] };
function bundle(props: any, inside = true) {
  const block = { type: 'block', id: 'one', block: 'form@2', props };
  return bundleFor(TENANT, (f: any) => {
    f.pages['page.learners'] = {
      format: 'ui/1', id: 'page.learners', route: '/learners', title: { t: 'title.new' }, params: f.pages['page.learners'].params, data: { all: { query: 'q.learners.list' } },
      layout: { type: 'stack', id: 'root', children: [inside ? { type: 'repeat', id: 'each', source: 'all', template: { type: 'stack', id: 'in', children: [block] } } : block] },
    };
  });
}
const codes = (b: any) => b.errors.filter((e: any) => !e.code.startsWith('ui.responsive')).map((e: any) => [e.code, e.params.field].filter(Boolean).join(' '));
const drawn = (b: any) => {
  const client = core.clients.find((c: any) => c.id === 'web-1')!;
  return JSON.stringify((compileScreen(b.bundle, { roles: ['manager'], size: 'expanded', client, locale: 'en', route: 'page.learners' }) as any).doc.root);
};

test('a form in a repeat reads a field of its row', () => {
  const ok = bundle({ ...EDIT, values: { level: 'item.level' } });
  assert.deepEqual(codes(ok), []);
  assert.match(drawn(ok), /"item\.level"/, 'FORM REPEAT ITEM: a value of the row denied the form');
  const bad = bundle({ ...EDIT, values: { notes: 'item.notes' } });
  assert.deepEqual(codes(bad), ['ui.ref.unknown_field item.notes'], 'FORM REPEAT UNKNOWN: a column the list does not return');
  assert.doesNotMatch(drawn(bad), /"form@2"/, 'FORM REPEAT DENY: the compiler sent a binding the rows do not answer');
});

test('a form in a repeat is named after its row and stays on the page', () => {
  assert.deepEqual(codes(bundle({ ...EDIT, item_title: undefined })), ['ui.form.repeat_needs_item_title'], 'FORM REPEAT NAME: several forms nobody can tell apart');
  assert.deepEqual(codes(bundle({ ...EDIT, title: { t: 'title.edit' } })), ['ui.form.repeat_two_titles']);
  assert.deepEqual(codes(bundle({ ...EDIT, on_success: { route: 'page.learners' } })), ['ui.form.repeat_leaves_page'], 'FORM REPEAT LEAVES: one save would drop what was typed in the other forms');
});

test('outside a repeat there is no row', () => {
  const own = { ...EDIT, args: { id: 'params.id' }, record: { query: 'q.learner.one', args: { id: 'params.id' } } };
  assert.deepEqual(codes(bundle(own, false)), ['ui.form.not_in_repeat item_title']);
  const { item_title: _, ...plain } = own;
  assert.deepEqual(codes(bundle({ ...plain, values: { level: 'item.level' } }, false)), ['ui.form.not_in_repeat level']);
  assert.doesNotMatch(drawn(bundle({ ...plain, values: { level: 'item.level' } }, false)), /"form@2"/);
});

test('a form keeps its state when its own save changed the row', () => {
  const p = { ...EDIT, values: { level: 'item.level' } };
  const at = (item: any) => formKey(p, { params: {}, item });
  assert.equal(at({ id: 'a', level: 'y7' }), at({ id: 'a', level: 'y8' }), 'FORM REPEAT KEY: the form started afresh and never said it was saved');
  assert.notEqual(at({ id: 'a' }), at({ id: 'b' }));
  assert.deepEqual([domId('one', { item: { id: 'a' } }), domId('one', {})], ['one-a', 'one'], 'each form’s labels point at its own inputs');
});

test('the form says whether its own write went through', () => {
  assert.deepEqual(
    [savedText(true, false, false, false), savedText(true, false, true, false), savedText(true, false, false, true), savedText(true, true, true, true), savedText(false, false, true, true)],
    [null, 'form.not_saved', 'form.not_saved', 'form.saved', null],
    'FORM REPEAT STATUS: the page does not show which forms are saved',
  );
});

test('a form belongs to the record it writes to, not only to its row', () => {
  const at = (p: any, item: any) => formKey({ ...EDIT, ...p }, { params: {}, item });
  const of = { args: { id: 'item.learner_id' }, record: { query: 'q.learner.one', args: { id: 'params.id' } } };
  assert.notEqual(at(of, { id: 'r', learner_id: 'a' }), at(of, { id: 'r', learner_id: 'b' }), 'FORM REPEAT TARGET: what was typed for one record would be saved on another');
  const read = { args: { id: 'params.id' }, record: { query: 'q.learner.one', args: { id: 'item.learner_id' } } };
  assert.notEqual(at(read, { id: 'r', learner_id: 'a' }), at(read, { id: 'r', learner_id: 'b' }), 'FORM REPEAT TARGET: the record it reads');
  const fixed = { values: { site_id: 'item.site_id', level: 'item.level' } };
  assert.notEqual(at(fixed, { id: 'r', site_id: 'a' }), at(fixed, { id: 'r', site_id: 'b' }), 'FORM REPEAT FIXED: a value sent and never shown is another one now');
  assert.equal(at(fixed, { id: 'r', site_id: 'a', level: 'y7' }), at(fixed, { id: 'r', site_id: 'a', level: 'y8' }));
  assert.notEqual(at(fixed, { level: 'y7' }), at(fixed, { level: 'y8' }), 'a row without an id is known by all it gives');
});

test('a form that makes a record per row makes one', () => {
  const row = { item: { id: 'a' } };
  assert.deepEqual([createLocked(row, 'create', 'ready'), createLocked(row, 'create', 'sending'), createLocked(row, 'create', 'made')], [false, true, true], 'FORM REPEAT ONCE');
  assert.deepEqual([createLocked(row, 'edit', 'sending'), createLocked(row, 'edit', 'made'), createLocked({}, 'create', 'sending'), createLocked({}, 'create', 'made')], [false, false, false, false], 'FORM REPEAT LOCK: an edit is saved again and again, and a create outside a repeat may be');
});

const FORM = { type: 'stack', children: [{ type: 'block', block: 'form@2' }] };
const rowsOf = (...ids: string[]) => ({ rows: ids.map((id) => ({ id })), can: {} }) as any;
function repeat(template: unknown = FORM, max = 2) {
  const held: HeldRows = { visit: '', rows: {}, forms: {} };
  return (now: any, loading = false, visit = 'v', id = 'each') => drawnRows(held, visit, { id, source: 'all', max, template }, now, loading).map((r) => r.key);
}

test('every form drawn stays, in its place, whatever the list becomes', () => {
  const at = repeat();
  assert.deepEqual(at(rowsOf('a', 'b', 'c')), ['a', 'b'], 'FORM REPEAT MAX');
  assert.deepEqual(at(rowsOf('c', 'b', 'a')), ['a', 'b'], 'FORM REPEAT STAYS: a new order took a form away with what was typed in it');
  assert.deepEqual(at(rowsOf('c', 'b')), ['a', 'b'], 'FORM REPEAT STAYS: a row that left the list took its form away');
  const few = repeat();
  assert.deepEqual([few(rowsOf('b')), few(rowsOf('a', 'b', 'c'))], [['b'], ['b', 'a']], 'a new row comes after, up to the most the page draws');
  assert.deepEqual(few(rowsOf('b'), false, 'v', 'other'), ['b'], 'each repeat holds its own forms');
  assert.deepEqual(few(rowsOf('z'), false, 'another visit'), ['z'], 'FORM REPEAT VISIT: rows of another page or other parameters were kept');
  const held: HeldRows = { visit: '', rows: {}, forms: {} };
  const draw = (level: string) => drawnRows(held, 'v', { id: 'each', source: 'all', max: 2, template: FORM }, { rows: [{ id: 'a', level }], can: {} } as any, false)[0].row.level;
  assert.deepEqual([draw('y7'), draw('y8')], ['y7', 'y8'], 'a form that stays reads the row as it is now');
});

test('a repeat keeps its rows while the page is read again and when that fails; without forms it follows the list', () => {
  for (const template of [FORM, { type: 'block', block: 'card@1' }]) {
    const at = repeat(template, 9);
    assert.deepEqual(at(undefined, true), []);
    at(rowsOf('a', 'b'));
    assert.deepEqual(at(undefined, true), ['a', 'b'], 'FORM REPEAT READING: the forms went while the page was read again');
    assert.deepEqual(at(rowsOf(), true), ['a', 'b'], 'FORM REPEAT LOADING: an answer of the read before');
    assert.deepEqual(at({ ...rowsOf(), error: { code: 'internal.error' } }), ['a', 'b'], 'FORM REPEAT FAILED READ: a failed read took the forms away');
  }
  const cards = repeat({ type: 'block', block: 'card@1' }, 9);
  cards(rowsOf('a', 'b'));
  assert.deepEqual(cards(rowsOf('c', 'b')), ['c', 'b'], 'FORM REPEAT CARDS: a card stayed after its row left the list');
  assert.deepEqual(repeat(FORM, 9)({ rows: [{ x: 1 }, { x: 2 }], can: {} }), ['#0', '#1']);
});

test('every form of a page is found, and every binding to its row checked', () => {
  const page = (root: any) =>
    bundleFor(TENANT, (f: any) => {
      f.pages['page.learners'] = { format: 'ui/1', id: 'page.learners', route: '/learners', title: { t: 'title.new' }, params: f.pages['page.learners'].params, data: { all: { query: 'q.learners.list' } }, layout: root };
    });
  const form = (props: any) => ({ type: 'block', id: 'one', block: 'form@2', props });
  const bare = { ...EDIT, item_title: undefined };
  const each = (template: any, id = 'each') => ({ type: 'repeat', id, source: 'all', template });
  const stack = (...children: any[]) => ({ type: 'stack', id: 'root', children });
  const has = (root: any, code: string) => codes(page(root)).includes(code);
  const NAMELESS = 'ui.form.repeat_needs_item_title';
  assert.ok(has(stack(each({ type: 'block', id: 'one', block: 'signature-pad@1', props: {}, fallback: { block: 'form@2', props: bare } })), NAMELESS), 'FORM REPEAT FALLBACK');
  assert.ok(has(stack({ type: 'tabs', id: 'tabs', tabs: [{ id: 't', label: { t: 'title.new' }, children: [each(form(bare))] }] }), NAMELESS), 'FORM REPEAT TABS');
  for (const side of ['primary', 'secondary']) assert.ok(has({ type: 'split', id: 'root', primary: [], secondary: [], [side]: [each(form(bare))] }, NAMELESS), `FORM REPEAT SPLIT ${side}`);
  assert.ok(has(stack(each(form({ ...EDIT, item_title: 'nope' }))), 'ui.ref.unknown_field item.nope'), 'FORM REPEAT TITLE FIELD');
  assert.ok(has(stack(each(form({ ...EDIT, args: { id: 'item.nope' } }))), 'ui.ref.unknown_field item.nope'), 'FORM REPEAT ARGS: the form would write to no record');
  assert.ok(has(stack(each(form({ ...EDIT, record: { query: 'q.learner.one', args: { id: 'item.nope' } } }))), 'ui.ref.unknown_field item.nope'), 'FORM REPEAT RECORD ARGS');
  // a list that does not return `id`
  const noId = bundle(EDIT).bundle.files.tenant.queries['q.learners.list'];
  assert.ok(noId.fields.includes('id'));
  const without = bundleFor(TENANT, (f: any) => {
    f.tenant.queries['q.learners.list'].fields = f.tenant.queries['q.learners.list'].fields.filter((x: string) => x !== 'id');
    f.pages['page.learners'] = { ...f.pages['page.learners'], data: { all: { query: 'q.learners.list' } }, layout: stack(each(form({ ...EDIT, args: { id: 'params.id' }, record: { query: 'q.learner.one', args: { id: 'params.id' } } }))) };
  });
  assert.ok(codes(without).includes('ui.ref.unknown_field item.id'), 'FORM REPEAT NO ID: nothing tells its forms apart');
  // the row of a repeat is gone after it
  const { item_title: _, ...plain } = EDIT;
  const after = { ...plain, args: { id: 'params.id' }, record: { query: 'q.learner.one', args: { id: 'params.id' } }, values: { level: 'item.level' } };
  const doc = drawn(page(stack(each(form(EDIT)), { ...form(after), id: 'after' })));
  assert.match(doc, /"one"/);
  assert.doesNotMatch(doc, /"after"/, 'FORM REPEAT AFTER: a form after the repeat read a row of it');
});
