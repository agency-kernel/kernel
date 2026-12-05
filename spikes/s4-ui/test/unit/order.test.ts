// order@1 (gap G98): rows become items in their order, a move writes only the rows whose order changes (one row when
// a value fits between the new neighbours), inside the order field's declared range; the compiler sends the block
// only with its query and its handles only with the update command.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import { BLOCK_PROPS, type ScreenDoc } from '@s4/schema';
import { editBody, itemsOf, move, plan, rangeOf, type Item } from '../../web/src/blocks/order/logic.ts';
import { addOrderPage, ORDER, ORDER_NODE, ORDER_PAGE_ID, ORDER_QUERY } from '../order.ts';
import { bundleFor, core } from './helpers.ts';

const F = { label: 'label' };
const items = (...o: number[]): Item[] => o.map((order, i) => ({ id: String.fromCharCode(97 + i), label: `L${i}`, order }));

test('rows become items sorted by order; rows without an id or an integer order are left out', () => {
  const rows = [
    { id: 'b', label: 'B', sort_order: 20, version: 3 },
    { id: 'a', label: 'A', sort_order: 10 },
    { id: 'c', label: 'C', sort_order: 1.5 },
    { label: 'D', sort_order: 5 },
    { id: 'e', label: null, sort_order: 20 },
  ];
  assert.deepEqual(itemsOf(rows, F), [
    { id: 'a', label: 'A', order: 10 },
    { id: 'b', label: 'B', order: 20, version: 3 },
    { id: 'e', label: '', order: 20 },
  ]);
  assert.deepEqual(itemsOf([{ id: 'x', label: 'X', rank: 2 }], { label: 'label', order: 'rank' }).map((x) => x.order), [2]);
});

test('a move writes only the moved row when a value fits between its new neighbours', () => {
  const l = items(10, 20, 30, 40);
  // d to second place: between 10 and 20
  assert.deepEqual(plan(move(l, 3, 1), 'd'), [{ id: 'd', order: 15 }]);
  // a to the end: after 40
  assert.deepEqual(plan(move(l, 0, 3), 'a'), [{ id: 'a', order: 50 }]);
  // d to the top: before 10
  assert.deepEqual(plan(move(l, 3, 0), 'd'), [{ id: 'd', order: 0 }]);
  // nothing moved: nothing written
  assert.deepEqual(plan(l, 'a'), []);
  assert.equal(move(l, 1, 1), l);
});

test('no free value: the list is renumbered and only the rows whose value changes are written', () => {
  // 10, 11, 12 and c moved between a and b: no integer between 10 and 11
  const after = move(items(10, 11, 12), 2, 1);
  assert.deepEqual(plan(after, 'c'), [
    { id: 'c', order: 20 },
    { id: 'b', order: 30 },
  ]);
  // ties: renumbered, the version of each written row kept for the optimistic check
  const tied = [
    { id: 'a', label: 'A', order: 0, version: 1 },
    { id: 'b', label: 'B', order: 0, version: 4 },
  ];
  assert.deepEqual(plan(move(tied, 1, 0), 'b'), [
    { id: 'b', order: 10, version: 4 },
    { id: 'a', order: 20, version: 1 },
  ]);
  assert.deepEqual(editBody(F, { id: 'b', order: 10, version: 4 }), { sort_order: 10, version: 4 });
  assert.deepEqual(editBody({ label: 'l', order: 'rank' }, { id: 'b', order: 7 }), { rank: 7 });
});

test('values stay inside the order field declared range', () => {
  assert.deepEqual(rangeOf({ min: 1, max: 100 }), { min: 1, max: 100 });
  assert.deepEqual(rangeOf({ max: 5 }), { min: 0, max: 5 });
  // to the end with the max nearly reached: halfway to the max, never past it
  assert.deepEqual(plan(move(items(10, 95), 0, 1), 'a', { min: 0, max: 100 }), [{ id: 'a', order: 98 }]);
  // to the top with the min reached: renumbered with the widest step that fits (c keeps 2: not written)
  assert.deepEqual(plan(move(items(0, 1, 2), 2, 0), 'c', { min: 0, max: 6 }), [
    { id: 'a', order: 4 },
    { id: 'b', order: 6 },
  ]);
  // no room at all
  assert.equal(plan(move(items(0, 1, 2), 2, 0), 'c', { min: 0, max: 2 }), null);
});

test('schema: fields.label required, edit a command, highlight a binding', () => {
  const s = BLOCK_PROPS['order@1'];
  assert.ok(s.safeParse(ORDER_NODE.props).success);
  assert.ok(!s.safeParse({ ...ORDER_NODE.props, fields: { order: 'sort_order' } }).success);
  assert.ok(!s.safeParse({ ...ORDER_NODE.props, edit: { command: ORDER.edit, extra: 1 } }).success);
  assert.ok(!s.safeParse({ ...ORDER_NODE.props, highlight: 'window.location.href' }).success);
});

test('highlight reads the page: a declared parameter or the page record, never another source', () => {
  const t = 'oakridge-tutoring';
  const errs = (h: string) => bundleFor(t, (f) => (addOrderPage(f), (f.pages[ORDER_PAGE_ID].layout.children[0].props.highlight = h))).errors;
  assert.deepEqual(errs('params.created'), [], 'a declared parameter');
  // `<data>.<field>` has the binding's shape (the page's record, G81): the validator names what it reads
  assert.ok(errs('window.location').some((e) => e.code === 'ui.ref.unknown_source' && e.params.source === 'window'), 'highlight reads a source the page does not have');
  assert.ok(errs('params.nope').some((e) => e.code === 'ui.binding.unknown_param' && e.params.param === 'nope'), 'highlight reads an undeclared parameter');
  assert.ok(errs('row.id').some((e) => e.code === 'ui.binding.no_row' && e.params.field === 'highlight'), 'highlight reads a row the block does not have');
});

const doc = (b: any, roles: string[]) => compileScreen(b, { roles, size: 'large', client: core.clients[0], locale: 'en', route: ORDER_PAGE_ID }).doc as ScreenDoc;
const block = (d: ScreenDoc) => {
  let out: any;
  walkDoc(d.root, (n) => n.type === 'block' && n.id === 'order' && (out = n));
  return out;
};

test('the block is sent with its query; the edit only with its command', () => {
  const t = 'oakridge-tutoring';
  const all = bundleFor(t, (f) => addOrderPage(f));
  assert.deepEqual(all.errors, []);
  assert.equal(block(doc(all.bundle, ['manager'])).props.edit.command, ORDER.edit);
  const ro = block(doc(bundleFor(t, (f) => addOrderPage(f, ['manager'], [])).bundle, ['manager']));
  assert.ok(ro && !ro.props.edit, 'a reader without the update command gets no edit');
  const noQuery = bundleFor(t, (f) => (addOrderPage(f), (f.cedar.roles.manager.queries = f.cedar.roles.manager.queries.filter((q: string) => q !== ORDER_QUERY)))).bundle;
  assert.equal(block(doc(noQuery, ['manager'])), undefined);
});
